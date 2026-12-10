//! Connecting a project to Claude Code (M1, moved out of the API in M2): the
//! AGENTS.md block and the `@AGENTS.md` line in CLAUDE.md, planned before
//! anything is written.

use grace_core::changes::Structural;
use grace_core::connect::planned;
use grace_core::keep::Keep;
use std::path::PathBuf;

fn maple(dir: &tempfile::TempDir) -> PathBuf {
    let project = dir.path().join("Maple & Moss");
    std::fs::create_dir_all(&project).unwrap();
    project
}

#[test]
fn plans_the_block_and_the_import_line() {
    let dir = tempfile::tempdir().unwrap();
    let project = maple(&dir);
    std::fs::write(project.join("CLAUDE.md"), "# Notes\n").unwrap();
    let mut keep = Keep::create(&project, "Maple & Moss");
    keep.add_rule("Use pnpm, never npm.", false).unwrap();
    keep.add_decision("Use PostgreSQL, not MySQL.", "2026-12-03")
        .unwrap();
    keep.save().unwrap();

    let plan = planned(&project).unwrap();
    let files: Vec<&str> = plan.iter().map(|change| change.file.as_str()).collect();
    assert_eq!(files, ["AGENTS.md", "CLAUDE.md"]);
    assert!(plan.iter().all(|change| change.optional));
    assert_eq!(plan[0].before, None);
    assert!(plan[0].after.contains("- [R1] Use pnpm, never npm."));
    assert!(
        plan[0]
            .after
            .contains("## Decisions\n- [D1] Use PostgreSQL, not MySQL."),
        "{}",
        plan[0].after
    );
    // AGENTS.md had no block: undo takes the block out and keeps the rest.
    assert_eq!(plan[0].structural, Some(Structural::RemoveBlock));
    assert_eq!(plan[1].before.as_deref(), Some("# Notes\n"));
    assert_eq!(plan[1].after, "# Notes\n\n@AGENTS.md\n");
    assert_eq!(
        plan[1].structural,
        Some(Structural::RemoveLine("@AGENTS.md".into()))
    );

    for change in &plan {
        std::fs::write(&change.path, &change.after).unwrap();
    }
    assert!(planned(&project).unwrap().is_empty(), "already connected");
}

#[test]
fn a_project_without_rules_is_not_planned() {
    let dir = tempfile::tempdir().unwrap();
    let err = planned(&maple(&dir)).unwrap_err().to_string();
    assert!(err.contains("Set up rules"), "{err}");
}
