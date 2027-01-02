//! Grace's entries in Claude Code's `.claude/settings.local.json` (M2 Task 7).

use grace_core::changes::{self, Structural, Write};
use grace_core::claude_settings::{
    self, HookPlan, hook_command, installed, plan_for, with_change_undone, with_grace_hooks,
    without_grace_hooks,
};
use grace_core::keep::{Keep, Rule};
use grace_core::store::Store;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn cli() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\Users\Test User\.grace\bin\grace.exe"
    } else {
        "/home/test user/.grace/bin/grace"
    })
}

fn plan(matcher: Option<&str>, compact: bool) -> HookPlan {
    HookPlan {
        pre_tool_use: matcher.map(String::from),
        session_start_compact: compact,
        session_start_brief: false,
    }
}

const COMMANDS: &str = "Bash|PowerShell";
const EDITS: &str = "Edit|Write|MultiEdit|NotebookEdit";

/// Laid out as Claude Code writes it: two spaces, and a newline at the end.
const CLAUDE_CODES: &str = r#"{
  "permissions": {
    "allow": [
      "Bash(pnpm test)",
      "Bash(git status)"
    ]
  },
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [
          {
            "type": "command",
            "command": "other-tool check"
          }
        ]
      }
    ]
  }
}
"#;

#[test]
fn adds_hooks_and_keeps_everything_else() {
    let both = plan(Some(COMMANDS), true);
    let after = with_grace_hooks(Some(CLAUDE_CODES), &cli(), &both)
        .unwrap()
        .unwrap();
    let pre = json!(hook_command(&cli(), "pre-tool-use"));
    let start = json!(hook_command(&cli(), "session-start"));
    let expected = format!(
        r#"{{
  "permissions": {{
    "allow": [
      "Bash(pnpm test)",
      "Bash(git status)"
    ]
  }},
  "hooks": {{
    "PreToolUse": [
      {{
        "matcher": "Bash",
        "hooks": [
          {{
            "type": "command",
            "command": "other-tool check"
          }}
        ]
      }},
      {{
        "matcher": "Bash|PowerShell",
        "hooks": [
          {{
            "type": "command",
            "command": {pre},
            "timeout": 5
          }}
        ]
      }}
    ],
    "SessionStart": [
      {{
        "matcher": "compact",
        "hooks": [
          {{
            "type": "command",
            "command": {start},
            "timeout": 5
          }}
        ]
      }}
    ]
  }}
}}
"#
    );
    assert_eq!(after, expected);

    // Windows line endings stay Windows line endings.
    let crlf = CLAUDE_CODES.replace('\n', "\r\n");
    let after = with_grace_hooks(Some(&crlf), &cli(), &both)
        .unwrap()
        .unwrap();
    assert_eq!(after, expected.replace('\n', "\r\n"));

    // Another layout stays too: four spaces, no newline at the end.
    let four = "{\n    \"permissions\": {\n        \"allow\": []\n    }\n}";
    let after = with_grace_hooks(Some(four), &cli(), &plan(Some(COMMANDS), false))
        .unwrap()
        .unwrap();
    assert!(
        after.starts_with(
            "{\n    \"permissions\": {\n        \"allow\": []\n    },\n    \"hooks\": {\n        \"PreToolUse\": [\n"
        ),
        "{after}"
    );
    assert!(after.ends_with("\n}"), "{after}");

    // With no file yet, Grace lays it out as Claude Code would.
    let created = with_grace_hooks(None, &cli(), &plan(Some(COMMANDS), false))
        .unwrap()
        .unwrap();
    assert!(
        created.starts_with("{\n  \"hooks\": {\n    \"PreToolUse\": [\n"),
        "{created}"
    );
    assert!(created.ends_with("}\n"), "{created}");
}

#[test]
fn adding_twice_changes_nothing() {
    let both = plan(Some(COMMANDS), true);
    let once = with_grace_hooks(Some(CLAUDE_CODES), &cli(), &both)
        .unwrap()
        .unwrap();
    assert_eq!(with_grace_hooks(Some(&once), &cli(), &both).unwrap(), None);
    assert_eq!(installed(&once), both);
    assert_eq!(installed(CLAUDE_CODES), HookPlan::default());

    // A wider matcher replaces Grace's entry instead of adding a second one.
    let wider = plan(Some(&format!("{COMMANDS}|{EDITS}")), true);
    let twice = with_grace_hooks(Some(&once), &cli(), &wider)
        .unwrap()
        .unwrap();
    assert_eq!(installed(&twice), wider);
    assert_eq!(twice.matches("hook claude-code pre-tool-use").count(), 1);
    assert!(twice.contains("other-tool check"), "{twice}");
}

fn rules(toml: &str) -> Vec<Rule> {
    Keep::parse(Path::new("keep.toml"), &format!("version = 1\n{toml}"))
        .unwrap()
        .rules()
        .unwrap()
}

#[test]
fn matcher_follows_the_blocks() {
    let rule = |id: &str, check: &str| {
        format!("[[rules]]\nid = \"{id}\"\ntext = \"A rule.\"\ncheck = {check}\n")
    };
    let npm = rule(
        "R1",
        r#"{ type = "bash_forbid", pattern = '\bnpm\b', block = true }"#,
    );
    let order = rule(
        "R2",
        r#"{ type = "require_before", first = 'pnpm test', then = 'git commit', block = true }"#,
    );
    let path = rule(
        "R3",
        r#"{ type = "path_forbid", glob = "migrations/**", block = true }"#,
    );
    let text = rule(
        "R4",
        r#"{ type = "text_forbid", pattern = 'console\.log', block = true }"#,
    );
    let watched = rule("R5", r#"{ type = "bash_forbid", pattern = '\bnpm\b' }"#);
    let all = format!("{COMMANDS}|{EDITS}");

    assert_eq!(
        plan_for(&rules(&watched), &HookPlan::default()),
        HookPlan::default()
    );
    assert_eq!(
        plan_for(&rules(&watched), &plan(None, true)),
        plan(None, true)
    );
    assert_eq!(
        plan_for(&rules(&format!("{npm}{order}")), &HookPlan::default()),
        plan(Some(COMMANDS), false)
    );
    assert_eq!(
        plan_for(&rules(&path), &HookPlan::default()),
        plan(Some(EDITS), false)
    );
    assert_eq!(
        plan_for(&rules(&format!("{text}{npm}")), &HookPlan::default()),
        plan(Some(&all), false)
    );
    assert_eq!(
        plan_for(&rules(&format!("{watched}{path}{npm}")), &plan(None, true)),
        plan(Some(&all), true)
    );
}

#[test]
fn refuses_invalid_json() {
    let both = plan(Some(COMMANDS), true);
    for text in ["{ \"permissions\": ", "not JSON"] {
        let invalid = "settings.local.json isn't valid JSON, so Grace changed nothing.";
        let err = with_grace_hooks(Some(text), &cli(), &both).unwrap_err();
        assert_eq!(err.to_string(), invalid);
        assert_eq!(without_grace_hooks(text).unwrap_err().to_string(), invalid);
        assert_eq!(installed(text), HookPlan::default());
    }
    // JSON, but not laid out as Claude Code reads it.
    for text in [
        "[]",
        r#"{ "hooks": [] }"#,
        r#"{ "hooks": { "PreToolUse": {} } }"#,
    ] {
        let err = with_grace_hooks(Some(text), &cli(), &both).unwrap_err();
        assert_eq!(
            err.to_string(),
            "settings.local.json isn't laid out the way Claude Code reads it, so Grace changed nothing."
        );
    }
}

#[test]
fn removes_only_graces_entries() {
    let both = plan(Some(COMMANDS), true);
    let with = with_grace_hooks(Some(CLAUDE_CODES), &cli(), &both)
        .unwrap()
        .unwrap();
    assert_eq!(
        without_grace_hooks(&with).unwrap().as_deref(),
        Some(CLAUDE_CODES)
    );
    assert_eq!(without_grace_hooks(CLAUDE_CODES).unwrap(), None);

    // A file that held only Grace's hooks is left as an empty object.
    let only = with_grace_hooks(None, &cli(), &both).unwrap().unwrap();
    assert_eq!(without_grace_hooks(&only).unwrap().as_deref(), Some("{}\n"));

    // Another tool's hook next to Grace's stays, and so does their group.
    let pre = hook_command(&cli(), "pre-tool-use");
    let mixed = serde_json::to_string_pretty(&json!({ "hooks": { "PreToolUse": [
        { "matcher": "Bash", "hooks": [
            { "type": "command", "command": pre, "timeout": 5 },
            { "type": "command", "command": "other-tool check" }
        ] }
    ] } }))
    .unwrap();
    let kept = serde_json::to_string_pretty(&json!({ "hooks": { "PreToolUse": [
        { "matcher": "Bash", "hooks": [
            { "type": "command", "command": "other-tool check" }
        ] }
    ] } }))
    .unwrap();
    assert_eq!(without_grace_hooks(&mixed).unwrap(), Some(kept));
}

#[test]
fn undo_takes_out_only_what_its_change_did() {
    // Grace's hooks once the change that took them from `before` to `after`
    // is undone, with `now` in the file and `needed` for the blocks still on.
    let undo = |now: &HookPlan, before: &HookPlan, after: &HookPlan, needed: Option<&str>| {
        let current = with_grace_hooks(Some(CLAUDE_CODES), &cli(), now)
            .unwrap()
            .unwrap_or_else(|| CLAUDE_CODES.to_string());
        let undone =
            with_change_undone(&current, &cli(), before, after, needed.map(String::from)).unwrap();
        installed(undone.as_deref().unwrap_or(&current))
    };
    let none = HookPlan::default();
    let commands = plan(Some(COMMANDS), false);
    let resend = plan(None, true);
    let both = plan(Some(COMMANDS), true);

    // A block turned on after the re-send hook: its undo keeps the re-send hook.
    assert_eq!(undo(&both, &resend, &both, None), resend);
    // The re-send hook goes with the change that added it, and a block that
    // stays on keeps its hook.
    assert_eq!(undo(&both, &commands, &both, Some(COMMANDS)), commands);
    // The hook's tools follow the blocks that stay on.
    let all = plan(
        Some("Bash|PowerShell|Edit|Write|MultiEdit|NotebookEdit"),
        false,
    );
    assert_eq!(
        undo(&all, &none, &commands, Some(EDITS)),
        plan(Some(EDITS), false)
    );
    // A hook someone took out since stays out...
    assert_eq!(undo(&none, &none, &commands, Some(COMMANDS)), none);
    // ...unless the change being undone took it out: undoing a block turned
    // off puts its hook back.
    assert_eq!(undo(&none, &commands, &none, Some(COMMANDS)), commands);
}

#[test]
fn the_brief_has_its_own_entry_next_to_the_re_send_one() {
    let resend = plan(Some(COMMANDS), true);
    let all = HookPlan {
        session_start_brief: true,
        ..resend.clone()
    };
    let with = with_grace_hooks(Some(CLAUDE_CODES), &cli(), &all)
        .unwrap()
        .unwrap();
    assert_eq!(installed(&with), all);
    let written: serde_json::Value = serde_json::from_str(&with).unwrap();
    let starts = written["hooks"]["SessionStart"].as_array().unwrap();
    let matchers: Vec<&str> = starts
        .iter()
        .map(|group| group["matcher"].as_str().unwrap())
        .collect();
    assert_eq!(matchers, ["compact", "startup|resume|clear"]);
    assert_eq!(
        starts[1]["hooks"][0]["command"],
        hook_command(&cli(), "session-start")
    );
    assert_eq!(with_grace_hooks(Some(&with), &cli(), &all).unwrap(), None);

    // Undoing the brief's change keeps the rest, and the other way around.
    let undone = with_change_undone(&with, &cli(), &resend, &all, Some(COMMANDS.into()))
        .unwrap()
        .unwrap();
    assert_eq!(installed(&undone), resend);
    let brief = HookPlan {
        session_start_brief: true,
        ..HookPlan::default()
    };
    let undone = with_change_undone(&with, &cli(), &brief, &all, None)
        .unwrap()
        .unwrap();
    assert_eq!(installed(&undone), brief);

    // A change recorded before the brief existed still reads.
    let old: HookPlan =
        serde_json::from_str(r#"{"pre_tool_use":"Bash","session_start_compact":true}"#).unwrap();
    assert_eq!(old, plan(Some("Bash"), true));
}

#[test]
fn undo_after_claude_code_edited_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Maple & Moss");
    let grace_home = dir.path().join("grace home");
    fs::create_dir_all(&grace_home).unwrap();
    let mut store = Store::open(&grace_home.join("grace.db")).unwrap();
    let path = claude_settings::settings_path(&project);
    assert!(path.ends_with(".claude/settings.local.json"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, CLAUDE_CODES).unwrap();

    let after = with_grace_hooks(Some(CLAUDE_CODES), &cli(), &plan(Some(COMMANDS), true))
        .unwrap()
        .unwrap();
    let write = Write {
        path: &path,
        contents: &after,
        summary: "Added Grace's hooks to Claude Code",
        group: None,
        structural: Some(Structural::RemoveClaudeHooks {
            before: HookPlan::default(),
            after: plan(Some(COMMANDS), true),
        }),
    };
    let change = changes::write(&mut store, &grace_home, &write)
        .unwrap()
        .unwrap();
    // Claude Code then saves a permission someone approved.
    let approve = |text: &str| {
        text.replace(
            "\"Bash(git status)\"",
            "\"Bash(git status)\",\n      \"Bash(pnpm lint)\"",
        )
    };
    fs::write(&path, approve(&after)).unwrap();

    changes::undo(&mut store, &grace_home, change.id).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), approve(CLAUDE_CODES));
}

#[test]
fn command_quotes_a_path_with_spaces() {
    let (plain, odd, odd_quoted) = if cfg!(windows) {
        (
            r"C:\Users\Test User\.grace\bin\grace.exe",
            r"C:\Users\Te$t `User`\grace.exe",
            r#""C:/Users/Te\$t \`User\`/grace.exe""#,
        )
    } else {
        (
            "/home/test user/.grace/bin/grace",
            r#"/home/te$t `user` "x"\y/grace"#,
            r#""/home/te\$t \`user\` \"x\"\\y/grace""#,
        )
    };
    let plain_quoted = format!("\"{}\"", plain.replace('\\', "/"));
    assert_eq!(
        hook_command(Path::new(plain), "pre-tool-use"),
        format!("{plain_quoted} hook claude-code pre-tool-use")
    );
    assert_eq!(
        hook_command(Path::new(odd), "session-start"),
        format!("{odd_quoted} hook claude-code session-start")
    );

    // Grace reads its own command back as bash would.
    let settings = with_grace_hooks(None, Path::new(odd), &plan(Some(COMMANDS), false))
        .unwrap()
        .unwrap();
    let hook = claude_settings::installed_hook(&settings).unwrap();
    assert_eq!(hook.matcher, COMMANDS);
    let program = if cfg!(windows) {
        odd.replace('\\', "/")
    } else {
        odd.to_string()
    };
    assert_eq!(
        hook.command,
        [program.as_str(), "hook", "claude-code", "pre-tool-use"]
    );
    assert_eq!(claude_settings::installed_hook(CLAUDE_CODES), None);
}

fn git(project: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(project)
        .args(args)
        .output()
        .is_ok_and(|output| output.status.success())
}

#[test]
fn gitignore_is_offered_only_when_needed() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("skipped: git isn't installed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    // Not a git repository: nothing to keep out of git.
    assert_eq!(claude_settings::gitignore_change(&project), None);

    assert!(git(&project, &["init", "-q"]));
    // Only this repository's own ignore files count here, whatever this
    // computer's global ignore list says.
    let excludes = dir.path().join("no excludes");
    fs::write(&excludes, "").unwrap();
    let excludes = excludes.to_string_lossy().replace('\\', "/");
    assert!(git(&project, &["config", "core.excludesFile", &excludes]));

    let line = ".claude/settings.local.json";
    let change = claude_settings::gitignore_change(&project).unwrap();
    assert_eq!(change.file, ".gitignore");
    assert_eq!(
        change.path,
        project.join(".gitignore").display().to_string()
    );
    assert_eq!(change.before, None);
    assert_eq!(change.after, format!("{line}\n"));
    assert!(change.optional);
    assert_eq!(change.structural, Some(Structural::RemoveLine(line.into())));

    fs::write(project.join(".gitignore"), "target/\n").unwrap();
    let change = claude_settings::gitignore_change(&project).unwrap();
    assert_eq!(change.before.as_deref(), Some("target/\n"));
    assert_eq!(change.after, format!("target/\n\n{line}\n"));

    // Once git ignores it, there's nothing to offer.
    fs::write(project.join(".gitignore"), "target/\n.claude/\n").unwrap();
    assert_eq!(claude_settings::gitignore_change(&project), None);
}

#[test]
fn planned_shows_the_settings_change_with_its_undo() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    let both = plan(Some(COMMANDS), true);
    let settings = |planned: &[grace_core::connect::PlannedChange]| {
        planned
            .iter()
            .find(|change| change.file == "settings.local.json")
            .cloned()
    };

    let planned = claude_settings::planned(&project, &cli(), &both).unwrap();
    let change = settings(&planned).unwrap();
    let path = claude_settings::settings_path(&project);
    assert_eq!(change.path, path.display().to_string());
    assert_eq!(change.before, None);
    assert!(!change.optional);
    assert_eq!(
        change.structural,
        Some(Structural::RemoveClaudeHooks {
            before: HookPlan::default(),
            after: both.clone(),
        })
    );
    assert_eq!(
        change.summary,
        "Add Grace's hooks to Claude Code, to refuse tool calls that break a blocked rule \
         and re-send pinned rules after a compaction"
    );

    // Once it's written, there's nothing left to do.
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, &change.after).unwrap();
    let planned = claude_settings::planned(&project, &cli(), &both).unwrap();
    assert_eq!(settings(&planned), None);

    let commands_only = plan(Some(COMMANDS), false);
    let planned = claude_settings::planned(&project, &cli(), &commands_only).unwrap();
    assert_eq!(
        settings(&planned).unwrap().summary,
        "Update Grace's hook in Claude Code, to refuse tool calls that break a blocked rule"
    );
    let planned = claude_settings::planned(&project, &cli(), &HookPlan::default()).unwrap();
    assert_eq!(
        settings(&planned).unwrap().summary,
        "Take Grace's hooks out of Claude Code"
    );
}

/// Someone else's program can take the same words.
#[test]
fn another_programs_hook_is_not_graces() {
    for command in [
        "lint-rules hook claude-code pre-tool-use",
        "/opt/disgrace hook claude-code pre-tool-use",
        "\"/opt/my tools/not grace\" hook claude-code pre-tool-use",
        "\"/opt/grace/lint\" hook claude-code pre-tool-use",
        "/opt/grace hook claude-codex pre-tool-use",
    ] {
        let theirs = json!({ "hooks": { "PreToolUse": [
            { "matcher": "Bash", "hooks": [{ "type": "command", "command": command }] }
        ] } })
        .to_string();
        assert_eq!(installed(&theirs), HookPlan::default(), "{command}");
        assert_eq!(without_grace_hooks(&theirs).unwrap(), None, "{command}");
    }
    // Hers, from any of her folders and from any version.
    for command in [
        "\"/home/me/.grace/bin/grace\" hook claude-code pre-tool-use",
        "\"C:/Users/Test User/.grace/bin/grace.exe\" hook claude-code pre-tool-use",
        "/home/me/.grace/bin/grace hook claude-code pre-tool-use",
        "grace hook claude-code pre-tool-use",
    ] {
        let hers = json!({ "hooks": { "PreToolUse": [
            { "matcher": "Bash", "hooks": [{ "type": "command", "command": command }] }
        ] } })
        .to_string();
        assert!(installed(&hers).pre_tool_use.is_some(), "{command}");
        assert!(without_grace_hooks(&hers).unwrap().is_some(), "{command}");
    }
}
