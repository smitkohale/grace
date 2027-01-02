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

fn with_a_rule(dir: &tempfile::TempDir) -> PathBuf {
    let project = maple(dir);
    let mut keep = Keep::create(&project, "Maple & Moss");
    keep.add_rule("Use pnpm, never npm.", false).unwrap();
    keep.save().unwrap();
    project
}

/// One file under two names needs the block once, and no line that names it.
#[cfg(unix)]
#[test]
fn a_claude_md_that_is_a_link_to_agents_md_is_left_alone() {
    use grace_core::changes;
    use grace_core::store::Store;
    for (link, to) in [
        ("CLAUDE.md", "AGENTS.md"),
        (".claude/CLAUDE.md", "../AGENTS.md"),
        ("AGENTS.md", "CLAUDE.md"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let project = with_a_rule(&dir);
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        let file = project.join(to.trim_start_matches("../"));
        std::fs::write(&file, "# Notes\n").unwrap();
        std::os::unix::fs::symlink(to, project.join(link)).unwrap();

        let plan = planned(&project).unwrap();
        let files: Vec<&str> = plan.iter().map(|change| change.file.as_str()).collect();
        assert_eq!(files, ["AGENTS.md"], "{link}");
        let (mut store, home) = (Store::open_in_memory().unwrap(), dir.path().join("grace"));
        let group = changes::begin_group(&store, "Connect").unwrap();
        for change in plan {
            let write = changes::Write {
                path: change.path.as_ref(),
                contents: &change.after,
                summary: &change.summary,
                group: Some(group),
                structural: change.structural,
            };
            changes::write(&mut store, &home, &write).unwrap();
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("- [R1] Use pnpm, never npm."), "{text}");
        assert!(planned(&project).unwrap().is_empty(), "already connected");
        changes::undo_group(&mut store, &home, group).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Notes\n");
    }
}

/// Claude Code reads the project's CLAUDE.md from `.claude` too. An import
/// there starts from that folder.
#[test]
fn a_claude_md_in_the_claude_folder_gets_the_line() {
    let dir = tempfile::tempdir().unwrap();
    let project = with_a_rule(&dir);
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    let claude = project.join(".claude").join("CLAUDE.md");
    std::fs::write(&claude, "# Notes\n- Small commits.\n").unwrap();
    let found = grace_core::keep::suggested_rules(&project);
    assert!(found.iter().any(|rule| rule.text == "Small commits."));

    let plan = planned(&project).unwrap();
    let files: Vec<&str> = plan.iter().map(|change| change.file.as_str()).collect();
    assert_eq!(files, ["AGENTS.md", ".claude/CLAUDE.md"]);
    assert_eq!(plan[1].path, claude.display().to_string());
    assert!(plan[1].after.ends_with("\n\n@../AGENTS.md\n"));
    assert_eq!(
        plan[1].structural,
        Some(Structural::RemoveLine("@../AGENTS.md".into()))
    );
    for change in &plan {
        std::fs::write(&change.path, &change.after).unwrap();
    }
    assert!(planned(&project).unwrap().is_empty(), "already connected");
    // One of the two that imports it is enough.
    std::fs::write(project.join("CLAUDE.md"), "# Notes\n").unwrap();
    assert!(planned(&project).unwrap().is_empty());
}
