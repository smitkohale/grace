//! Grace's entries in Codex's own `hooks.json` (M4 Task 7).

use grace_core::ToolId;
use grace_core::codex_settings::{
    self, CodexHooks, HookState, HookStates, hook_command, hooks_path, installed, with_grace_hooks,
    without_grace_hooks,
};
use grace_core::hooklog::{self, Decision, Entry};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn cli() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\Users\Some Name\.grace\bin\grace.exe"
    } else {
        "/home/some name/.grace/bin/grace"
    })
}

/// What Codex 0.180 itself calls Grace's two entries, run from [`cli`].
const FINGERPRINTS: [&str; 2] = if cfg!(windows) {
    [
        "sha256:b1c508643d03917515808dc2d223e79a914004ae0b6e1e1c7df9bccddacf528f",
        "sha256:22ceff6eb8f8aa65e7e2e7d2f5c24019c70d035d5341b6cefff2467d9e9b2f3c",
    ]
} else {
    [
        "sha256:cb5cbbfb8d1f478b5610615ee711454b0a6e2d1b3b00f7b8ac28eebc9475b16e",
        "sha256:a23bd1912f335fc37f85c0dac52a137c968d2114a5e0d4818820e5e13fc58f47",
    ]
};

const NONE: CodexHooks = CodexHooks {
    pre_tool_use: false,
    session_start: false,
};
const CHECK: CodexHooks = CodexHooks {
    pre_tool_use: true,
    ..NONE
};
const START: CodexHooks = CodexHooks {
    session_start: true,
    ..NONE
};
const BOTH: CodexHooks = CodexHooks {
    pre_tool_use: true,
    session_start: true,
};

/// Someone's own hooks, laid out their own way.
const THEIRS: &str = r#"{
    "description": "My own hooks.",
    "hooks": {
        "PreToolUse": [
            {
                "matcher": "^Bash$",
                "hooks": [
                    {
                        "type": "command",
                        "command": "python my_check.py"
                    }
                ]
            }
        ],
        "Stop": [
            {
                "hooks": [
                    {
                        "type": "command",
                        "command": "python bell.py"
                    }
                ]
            }
        ]
    }
}
"#;

fn with(current: Option<&str>, wanted: CodexHooks) -> String {
    with_grace_hooks(current, &cli(), wanted).unwrap().unwrap()
}

fn read(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn adds_graces_entries_last_and_keeps_everything_else() {
    let command = |event: &str| json!(hook_command(&cli(), event));
    let (check, start) = (command("pre-tool-use"), command("session-start"));
    let created = with(None, BOTH);
    assert_eq!(
        created,
        format!(
            r#"{{
  "hooks": {{
    "PreToolUse": [
      {{
        "matcher": "Bash|apply_patch",
        "hooks": [
          {{
            "type": "command",
            "command": {check},
            "timeout": 5,
            "statusMessage": "Checking your rules with Grace"
          }}
        ]
      }}
    ],
    "SessionStart": [
      {{
        "hooks": [
          {{
            "type": "command",
            "command": {start},
            "timeout": 5,
            "statusMessage": "Getting your notes from Grace"
          }}
        ]
      }}
    ]
  }}
}}
"#
        )
    );
    assert_eq!(installed(&created), BOTH);

    // Theirs stay first, because Codex trusts a hook by its place.
    let after = with(Some(THEIRS), CHECK);
    assert_eq!(installed(&after), CHECK);
    let (mut now, was) = (read(&after), read(THEIRS));
    let pre = now["hooks"]["PreToolUse"].as_array_mut().unwrap();
    assert_eq!(pre.len(), 2);
    assert_eq!(pre[1], read(&created)["hooks"]["PreToolUse"][0]);
    pre.pop();
    assert_eq!(now, was);
    // In their layout, and everything before Grace's entry as it was.
    let same = THEIRS.split("            }\n        ],\n").next().unwrap();
    assert!(after.starts_with(same), "{after}");

    assert_eq!(installed(THEIRS), NONE);
}

#[test]
fn an_entry_thats_right_is_left_alone() {
    let once = with(Some(THEIRS), BOTH);
    assert_eq!(with_grace_hooks(Some(&once), &cli(), BOTH).unwrap(), None);
    assert_eq!(with_grace_hooks(None, &cli(), NONE).unwrap(), None);

    // One that runs another copy of Grace is put right where it stands, so
    // nobody else's hook moves.
    let theirs_after = once.replacen(
        "            }\n        ],\n        \"Stop\"",
        "            },\n            {\n                \"hooks\": []\n            }\n        ],\n        \"Stop\"",
        1,
    );
    let old = theirs_after.replace(".grace", ".old-grace");
    let repaired = with(Some(&old), BOTH);
    assert_eq!(repaired, theirs_after);
}

#[test]
fn taking_it_out_leaves_the_others_in_their_place() {
    // Grace's was last, so nothing is left of it.
    let after = with(Some(THEIRS), BOTH);
    assert_eq!(without_grace_hooks(&after).unwrap().unwrap(), THEIRS);
    assert_eq!(without_grace_hooks(THEIRS).unwrap(), None);
    let alone = without_grace_hooks(&with(None, BOTH)).unwrap().unwrap();
    assert_eq!(read(&alone), json!({}));

    // Someone added a hook after it. Codex would ask about that one again if
    // it moved up, so an empty group keeps its place.
    let mut later = read(&after);
    let theirs = json!({ "hooks": [{ "type": "command", "command": "python later.py" }] });
    let pre = later["hooks"]["PreToolUse"].as_array_mut().unwrap();
    pre.push(theirs.clone());
    let later = serde_json::to_string_pretty(&later).unwrap();
    let out = read(&without_grace_hooks(&later).unwrap().unwrap());
    assert_eq!(out["hooks"]["PreToolUse"][1], json!({ "hooks": [] }));
    assert_eq!(out["hooks"]["PreToolUse"][2], theirs);
    assert_eq!(out["hooks"].get("SessionStart"), None);

    // Only the one that isn't wanted any more goes.
    let less = with(Some(&after), START);
    assert_eq!(installed(&less), START);
}

#[test]
fn refuses_a_file_that_isnt_laid_out_as_codex_reads_it() {
    for (text, why) in [
        (
            "{ \"hooks\": ",
            "hooks.json isn't valid JSON, so Grace changed nothing.",
        ),
        (
            "[]",
            "hooks.json isn't laid out the way Codex reads it, so Grace changed nothing.",
        ),
        (
            r#"{ "hooks": { "PreToolUse": {} } }"#,
            "hooks.json isn't laid out the way Codex reads it, so Grace changed nothing.",
        ),
    ] {
        let err = with_grace_hooks(Some(text), &cli(), CHECK).unwrap_err();
        assert_eq!(err.to_string(), why);
        assert_eq!(installed(text), NONE);
    }
}

/// Codex runs a hook in the chat's own shell: PowerShell or cmd on Windows,
/// zsh or bash elsewhere. The command has to work in each.
#[test]
fn the_command_works_in_every_shell() {
    let command = |path: &str| hook_command(Path::new(path), "pre-tool-use");
    if cfg!(windows) {
        for (path, program) in [
            (
                r"C:\Users\Ana\.grace\bin\grace.exe",
                r"C:\Users\Ana\.grace\bin\grace.exe",
            ),
            (
                r"C:\Users\Some Name\.grace\bin\grace.exe",
                r#"C:\Users\"Some Name"\.grace\bin\grace.exe"#,
            ),
            (
                r"D:\R&D (old)\it's\grace.exe",
                r#"D:\"R&D (old)"\"it's"\grace.exe"#,
            ),
        ] {
            assert_eq!(command(path), format!("{program} hook codex pre-tool-use"));
        }
    } else {
        assert_eq!(
            command(r#"/home/te$t `user`/"x"/grace"#),
            r#""/home/te\$t \`user\`/\"x\"/grace" hook codex pre-tool-use"#
        );
    }
}

struct Setup {
    _dir: TempDir,
    codex_home: PathBuf,
    grace_home: PathBuf,
}

impl Setup {
    fn new() -> Setup {
        let dir = TempDir::new().unwrap();
        let (codex_home, grace_home) = (dir.path().join(".codex"), dir.path().join(".grace"));
        fs::create_dir_all(&codex_home).unwrap();
        Setup {
            _dir: dir,
            codex_home,
            grace_home,
        }
    }

    fn hooks(&self, text: &str) {
        fs::write(hooks_path(&self.codex_home), text).unwrap();
    }

    fn config(&self, text: &str) {
        fs::write(self.codex_home.join("config.toml"), text).unwrap();
    }

    /// The state that Codex keeps for the hook at `place`.
    fn state(&self, place: &str, settings: &str) -> String {
        let file = hooks_path(&self.codex_home);
        format!("[hooks.state.'{}:{place}']\n{settings}\n", file.display())
    }

    fn states(&self) -> (HookState, HookState) {
        let HookStates {
            pre_tool_use,
            session_start,
        } = codex_settings::states(&self.codex_home, &self.grace_home);
        (pre_tool_use, session_start)
    }

    fn ran(&self, tool: &str, ai: ToolId, ts: &str) {
        let entry = Entry {
            ts: ts.into(),
            ai,
            project: None,
            session_id: "a".into(),
            tool_use_id: None,
            input_hash: String::new(),
            tool: tool.into(),
            decision: Decision::Allow,
            rule_id: None,
            matched: None,
            ms: 1.0,
            error: None,
        };
        hooklog::append(&self.grace_home, &entry).unwrap();
    }
}

#[test]
fn says_whether_codex_runs_them() {
    use HookState::{Off, On, SwitchedOff, Waiting};
    let s = Setup::new();
    assert_eq!(s.states(), (Off, Off));
    s.hooks(&with(Some(THEIRS), BOTH));
    // Until the person presses Trust, Codex passes over them.
    assert_eq!(s.states(), (Waiting, Waiting));

    let trust = |fingerprint: &str| format!("trusted_hash = \"{fingerprint}\"");
    let [check, start] = FINGERPRINTS;
    let place = "pre_tool_use:1:0";
    s.config(&s.state(place, &trust(check)));
    assert_eq!(s.states(), (On, Waiting));
    s.config(&(s.state(place, &trust(check)) + &s.state("session_start:0:0", &trust(start))));
    assert_eq!(s.states(), (On, On));

    // Trusted once, and changed since; or somebody else's, at another place.
    s.config(&s.state(place, &trust(start)));
    assert_eq!(s.states(), (Waiting, Waiting));
    s.config(&s.state("pre_tool_use:0:0", &trust(check)));
    assert_eq!(s.states(), (Waiting, Waiting));

    // Switched off in Codex: this one, or all of them.
    let off = format!("enabled = false\n{}", trust(check));
    s.config(&s.state(place, &off));
    assert_eq!(s.states(), (SwitchedOff, Waiting));
    for all in ["hooks", "codex_hooks"] {
        let all = format!("[features]\n{all} = false\n");
        s.config(&(all + &s.state(place, &trust(check))));
        assert_eq!(s.states(), (SwitchedOff, SwitchedOff));
    }
    // Settings that Grace can't read say nothing about trust.
    s.config("[hooks");
    assert_eq!(s.states(), (Waiting, Waiting));
}

/// A self-test runs only what's really Grace's, and says why it can't show
/// that a block works. (`self_test_covers_codex_too` runs the program itself.)
#[test]
fn a_self_test_says_why_codex_wouldnt_ask_grace() {
    let s = Setup::new();
    let project = s.codex_home.join("Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    let rules = r#"version = 1
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
check = { type = "bash_forbid", pattern = '\bnpm install\b', block = true }
[[rules]]
id = "R2"
text = "Never edit files in migrations/."
check = { type = "path_forbid", glob = "migrations/**", block = true }
"#;
    fs::write(project.join(".grace/keep.toml"), rules).unwrap();
    let test = || {
        let tested = codex_settings::self_test(&s.codex_home, &project, &s.grace_home);
        let results = tested.unwrap().into_iter();
        let results: Vec<_> = results
            .map(|one| {
                assert!(!one.refused, "{one:?}");
                (one.tool, one.message)
            })
            .collect();
        let note = codex_settings::test_brief(&s.codex_home, &project, &s.grace_home);
        (results, note.unwrap_err())
    };
    let both = |why: &str| {
        let asked = ["Bash", "apply_patch"].map(|tool| (tool.to_string(), why.to_string()));
        (asked.to_vec(), why.to_string())
    };
    assert_eq!(test(), both("Grace's hook isn't in Codex's settings."));

    // Any program can call itself that.
    s.hooks(&with(None, BOTH));
    let other = "Codex's settings run another program as Grace's hook, so Grace didn't run it.";
    assert_eq!(test(), both(other));

    // Someone had Codex ask about commands only. A stand-in for Grace's own
    // program can't start.
    let own = grace_core::sidecar::installed_cli(&s.grace_home);
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(&own, "#!/no/such/program\n").unwrap();
    let text = with_grace_hooks(None, &own, BOTH).unwrap().unwrap();
    for (matcher, edits) in [
        ("Bash", false),
        ("^Ba", false),
        ("Bash|Write", true),
        ("Bash|_p.tch", true),
        ("*", true),
    ] {
        s.hooks(&text.replace("Bash|apply_patch", matcher));
        let (asked, _) = test();
        let why = "Codex doesn't run Grace's hook for apply_patch calls.";
        assert!(
            asked[0].1.contains("couldn't start"),
            "{matcher}: {asked:?}"
        );
        assert_eq!(asked[1].1 != why, edits, "{matcher}: {asked:?}");
    }
}

/// Should Codex ever count its fingerprints another way, a hook that has run
/// is trusted all the same.
#[test]
fn a_hook_that_ran_is_trusted() {
    use HookState::{On, Waiting};
    let s = Setup::new();
    s.hooks(&with(None, BOTH));
    let soon = |seconds: i64| {
        let ms = grace_core::timefmt::now_ms() + seconds * 1000;
        grace_core::timefmt::format_rfc3339_ms(ms)
    };
    // Before the entry was written, and in the other AI.
    s.ran("Bash", ToolId::Codex, &soon(-3600));
    s.ran("Bash", ToolId::ClaudeCode, &soon(60));
    assert_eq!(s.states(), (Waiting, Waiting));
    s.ran("PowerShell", ToolId::Codex, &soon(60));
    assert_eq!(s.states(), (On, Waiting));
    s.ran("SessionStart", ToolId::Codex, &soon(60));
    assert_eq!(s.states(), (On, On));
}

/// Someone else's program can take the same words.
#[test]
fn another_programs_hook_is_not_graces() {
    let with = |command: &str| {
        json!({ "hooks": { "PreToolUse": [
            { "matcher": "Bash", "hooks": [{ "type": "command", "command": command }] }
        ] } })
        .to_string()
    };
    for command in [
        "lint-rules hook codex pre-tool-use",
        r#"C:\Tools\"not grace.exe" hook codex pre-tool-use"#,
    ] {
        assert_eq!(installed(&with(command)), NONE, "{command}");
        assert_eq!(without_grace_hooks(&with(command)).unwrap(), None);
    }
    for command in [
        r#"C:\Users\"Test User"\.grace\bin\grace.exe hook codex pre-tool-use"#,
        r#""/home/test user/.grace/bin/grace" hook codex pre-tool-use"#,
    ] {
        assert_eq!(installed(&with(command)), CHECK, "{command}");
    }
}
