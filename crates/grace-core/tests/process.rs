//! Every program Grace starts goes through `process::command`, so Grace's
//! desktop app, which has no console, never flashes a console window on
//! Windows.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_program_grace_starts_opens_no_console_window() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let helper = repo.join("crates/grace-core/src/process.rs");
    let mut files = Vec::new();
    for dir in [
        "crates/grace-core/src",
        "crates/grace-cli/src",
        "app/src-tauri/src",
    ] {
        rust_files(&repo.join(dir), &mut files);
    }
    let mut raw = Vec::new();
    for file in files.iter().filter(|file| **file != helper) {
        let text = fs::read_to_string(file).unwrap();
        for (n, line) in text.lines().enumerate() {
            if line.contains("Command::new(") {
                let shown = file.strip_prefix(&repo).unwrap_or(file);
                raw.push(format!("{}:{}", shown.display(), n + 1));
            }
        }
    }
    assert!(
        raw.is_empty(),
        "start programs with process::command: {raw:?}"
    );
    assert!(
        helper.exists(),
        "process.rs is the one way to start a program"
    );
}
