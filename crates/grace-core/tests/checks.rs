//! Checks on rules: what counts as breaking a rule, tested without AI.

use grace_core::checks::{
    COMMAND_TOOLS, Call, Check, CheckKind, Compiled, EDIT_TOOLS, OrderState, pattern_to_plain,
    plain_to_pattern, suggest,
};
use serde_json::{Value, json};
use std::path::Path;

const PROJECT: &str = r"C:\Users\Test User\Projects\Maple & Moss";

fn compiled(kind: CheckKind, applies_to: &[&str]) -> Compiled {
    let applies_to: Vec<String> = applies_to.iter().map(|g| g.to_string()).collect();
    Compiled::new(&Check { kind, block: false }, &applies_to).unwrap()
}

/// The matched part, or `None`, for one call with a fresh order state.
fn part(check: &Compiled, tool: &str, input: Value) -> Option<String> {
    let mut order = OrderState::default();
    check
        .check(
            &Call {
                tool,
                input: &input,
            },
            Path::new(PROJECT),
            &mut order,
        )
        .map(|m| m.part)
}

fn bash(pattern: &str) -> CheckKind {
    CheckKind::BashForbid {
        pattern: pattern.into(),
    }
}

#[test]
fn command_checks_cover_bash_and_powershell() {
    let check = compiled(bash(r"\bnpm install\b"), &[]);
    let run = |command: &str| json!({ "command": command, "description": "x" });
    assert_eq!(
        part(&check, "Bash", run("npm install left-pad")).as_deref(),
        Some("npm install")
    );
    assert_eq!(
        part(&check, "PowerShell", run("cd app; npm install")).as_deref(),
        Some("npm install")
    );
    assert_eq!(part(&check, "Bash", run("pnpm install")), None);
    assert_eq!(
        part(
            &check,
            "Write",
            json!({ "file_path": "a.sh", "content": "npm install" })
        ),
        None,
        "commands are checked only in command tools"
    );
}

#[test]
fn plain_words_match_only_where_a_command_starts() {
    let check = compiled(bash(&plain_to_pattern("npm")), &[]);
    let found = |tool: &str, command: &str| part(&check, tool, json!({ "command": command }));
    for command in [
        "npm install",
        "cd app && npm ci",
        "pnpm lint; npm test",
        "sudo -E npm install -g left-pad",
        "NODE_ENV=test npm test",
        "env CI=1 npm test",
        "(cd app; npm run build)",
        "echo $(npm bin)",
        "if npm test; then echo ok; fi",
        "ls | xargs npm install",
        "/usr/local/bin/npm install",
        "make build\nnpm publish",
        "echo ${#files[@]}; npm ci",
        "cat <<< \"x\"\nnpm ci",
    ] {
        assert_eq!(found("Bash", command).as_deref(), Some("npm"), "{command}");
    }
    for command in [
        "pnpm add -D npm-run-all",
        "git commit -m \"Use pnpm, not npm\"",
        "grep -n npm package.json",
        "cat package.json | grep -c npm",
        "echo 'npm install'",
        "ls # ; npm",
        "git commit -F - <<'EOF'\nnpm install is gone\nEOF",
        "cat <<-END > notes.md\n\tnpm install\n\tEND\npnpm test",
    ] {
        assert_eq!(found("Bash", command), None, "{command}");
    }
    // PowerShell's own ways of starting a command.
    for command in [
        "& npm install",
        "if ($ok) { npm test }",
        "Set-Location app; npm ci",
        r"C:\nodejs\npm.cmd install",
        "$out = npm install 2>&1",
    ] {
        assert_eq!(
            found("PowerShell", command).as_deref(),
            Some("npm"),
            "{command}"
        );
    }
    for command in [
        "Select-String -Pattern npm package.json",
        "git commit -m @'\nnpm install is gone\n'@",
        "Write-Output \"npm `\"x`\" ; npm\"",
        "<# npm install #> pnpm test",
    ] {
        assert_eq!(found("PowerShell", command), None, "{command}");
    }
    // A wide character before a quote or a comment is no trouble.
    assert_eq!(
        found("Bash", "echo “—” # é\nnpm ci").as_deref(),
        Some("npm")
    );
    // A program named with its path matches as written, or by its name.
    let script = compiled(bash(&plain_to_pattern("./deploy.sh")), &[]);
    for command in ["./deploy.sh prod", "cd ops && ./deploy.sh"] {
        assert_eq!(
            part(&script, "Bash", json!({ "command": command })).as_deref(),
            Some("./deploy.sh"),
            "{command}"
        );
    }
    // A pattern someone wrote matches anywhere, as written.
    let written = compiled(bash(r"npm\s+(install|ci)"), &[]);
    assert_eq!(
        part(&written, "Bash", json!({ "command": "echo npm install" })).as_deref(),
        Some("npm install")
    );
}

/// A command that another one runs breaks the rule just the same.
#[test]
fn a_command_behind_another_one_is_found() {
    let check = compiled(bash(&plain_to_pattern("npm")), &[]);
    let found = |tool: &str, command: &str| part(&check, tool, json!({ "command": command }));
    for command in [
        "timeout 60 npm test",
        "timeout -k 5 --signal KILL 1m npm test",
        "timeout --preserve-status 60 npm test",
        "sudo -u me npm i",
        "sudo -Eu me npm i",
        "sudo --user me npm i",
        "sudo -p 'my password' npm i",
        "nice -n 10 npm i",
        "nice -n10 npm i",
        "xargs -n 1 npm i",
        "ls | xargs -0 -P 4 -I {} npm i {}",
        "env -u CI npm test",
        "NAME=\"a b\" npm test",
        "sudo timeout 60 nice -n 5 npm i",
        "bash -c \"npm install\"",
        "bash -lc 'cd app && npm install'",
        "bash -euo pipefail -c 'npm ci'",
        "/bin/sh -c npm",
        "zsh -c \"echo \\\"hi\\\"; npm ci\"",
        "timeout 60 bash -c 'sudo -u me npm i'",
        "bash -c \"sh -c 'npm i'\"",
        "cmd /c npm install",
        "cmd.exe //c \"cd app && npm install\"",
        "cmd /d /s /C \"npm install\"",
        "powershell -Command \"npm install\"",
        "powershell.exe -NoProfile -ExecutionPolicy Bypass -command 'cd app; npm ci'",
        "pwsh -c npm install",
        "powershell \"npm install\"",
    ] {
        assert_eq!(found("Bash", command).as_deref(), Some("npm"), "{command}");
    }
    for command in [
        "bash -c \"npm install\"",
        "cmd /c \"npm install\"",
        "pwsh -Command \"Write-Output `\"hi`\"; npm ci\"",
        "powershell -Command { npm install }",
    ] {
        let found = found("PowerShell", command);
        assert_eq!(found.as_deref(), Some("npm"), "{command}");
    }
    for command in [
        "echo \"npm install\"",
        "timeout 60 echo npm",
        "timeout 60 git commit -m 'bash -c \"npm install\"'",
        "git commit -m \"Run bash -c 'npm install'\"",
        "bash -c \"echo 'npm install'\"",
        "bash -c \"echo \\\"hi; npm install\\\"\"",
        "bash -c 'git commit -m \"gone; npm install\"'",
        "bash -c 'pnpm install' npm",
        "bash scripts/npm.sh -c npm",
        "sudo -u npm pnpm i",
        "xargs -I npm echo npm",
        "cmd /c echo npm install",
        "pwsh -File npm.ps1 -Command npm",
        "powershell -Command \"Write-Output 'npm install'\"",
        "grep -c npm package.json",
        "— bash -c “npm install”",
        "bash -c",
        "timeout 60",
        "bash -c \"",
    ] {
        assert_eq!(found("Bash", command), None, "{command}");
    }
    let text = "pwsh -Command \"Write-Output `\"gone; npm install`\"\"";
    assert_eq!(found("PowerShell", text), None);
    // Commands inside each other come to an end.
    found("Bash", &"bash -c ".repeat(5_000));
    // And no mix of quotes, escapes and wide characters stops the check.
    let parts = [
        "bash -c ",
        "cmd /c ",
        "pwsh -Command ",
        "timeout ",
        "sudo -u ",
        "\"",
        "'",
        "\\",
        "`",
        "é",
        "“",
        " ",
        ";",
        "npm",
        "$(",
        "<<E",
        "\n",
        "\u{2003}",
    ];
    let mut seed = 7_u32;
    for _ in 0..20_000 {
        let mut command = String::new();
        for _ in 0..8 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            command.push_str(parts[(seed >> 16) as usize % parts.len()]);
        }
        for tool in COMMAND_TOOLS {
            found(tool, &command);
        }
    }
}

#[test]
fn run_this_first_counts_only_commands_that_run() {
    let check = compiled(
        CheckKind::RequireBefore {
            first: plain_to_pattern("pnpm test"),
            then: plain_to_pattern("git commit"),
        },
        &[],
    );
    let mut order = OrderState::default();
    let mut breaks = |command: &str| {
        let input = json!({ "command": command });
        check
            .check(
                &Call {
                    tool: "Bash",
                    input: &input,
                },
                Path::new(PROJECT),
                &mut order,
            )
            .is_some()
    };
    assert!(
        !breaks("grep -rn \"git commit\" docs"),
        "a search isn't a commit"
    );
    assert!(
        breaks("echo pnpm test && git commit -m a"),
        "echoing the test isn't running it"
    );
    assert!(!breaks("pnpm test && git commit -m b"));
}

#[test]
fn path_checks_match_project_relative_paths() {
    let check = compiled(
        CheckKind::PathForbid {
            glob: "migrations/**".into(),
        },
        &[],
    );
    let windows = format!(r"{PROJECT}\migrations\001.sql");
    assert_eq!(
        part(
            &check,
            "Edit",
            json!({ "file_path": windows, "old_string": "a", "new_string": "b" })
        )
        .as_deref(),
        Some("migrations/001.sql")
    );
    let slashes = format!("{}/migrations/deep/002.sql", PROJECT.replace('\\', "/"));
    assert_eq!(
        part(
            &check,
            "Write",
            json!({ "file_path": slashes, "content": "x" })
        )
        .as_deref(),
        Some("migrations/deep/002.sql")
    );
    let notebook = format!(r"{PROJECT}\migrations\plan.ipynb");
    assert_eq!(
        part(
            &check,
            "NotebookEdit",
            json!({ "notebook_path": notebook, "new_source": "x" })
        )
        .as_deref(),
        Some("migrations/plan.ipynb")
    );
    let other = format!(r"{PROJECT}\src\migrations.ts");
    assert_eq!(
        part(
            &check,
            "Write",
            json!({ "file_path": other, "content": "x" })
        ),
        None
    );
    assert_eq!(
        part(
            &check,
            "Bash",
            json!({ "command": "cat migrations/001.sql" })
        ),
        None,
        "paths are checked only in edit tools"
    );
}

#[test]
fn path_case_matches_on_windows_only() {
    let check = compiled(
        CheckKind::PathForbid {
            glob: "migrations/**".into(),
        },
        &[],
    );
    let upper = format!(r"{PROJECT}\MIGRATIONS\001.sql");
    let found = part(
        &check,
        "Write",
        json!({ "file_path": upper, "content": "x" }),
    );
    assert_eq!(found.is_some(), cfg!(windows), "{found:?}");
}

#[test]
fn paths_outside_the_project_never_match() {
    let check = compiled(CheckKind::PathForbid { glob: "**".into() }, &[]);
    for outside in [
        r"C:\Users\Test User\Projects\Other\migrations\001.sql".to_string(),
        format!(r"{PROJECT} Two\migrations\001.sql"),
        format!(r"{PROJECT}\..\Other\migrations\001.sql"),
        "D:\\elsewhere\\file.txt".to_string(),
    ] {
        assert_eq!(
            part(
                &check,
                "Write",
                json!({ "file_path": outside, "content": "x" })
            ),
            None,
            "{outside}"
        );
    }
}

#[test]
fn text_checks_read_every_edit_field() {
    let check = compiled(
        CheckKind::TextForbid {
            pattern: r"console\.log".into(),
        },
        &[],
    );
    let file = format!(r"{PROJECT}\src\app.ts");
    let found = |tool: &str, input: Value| part(&check, tool, input);
    assert_eq!(
        found(
            "Write",
            json!({ "file_path": file, "content": "console.log(1)" })
        )
        .as_deref(),
        Some("console.log")
    );
    assert_eq!(
        found(
            "Edit",
            json!({ "file_path": file, "old_string": "x", "new_string": "console.log(x)" })
        )
        .as_deref(),
        Some("console.log")
    );
    assert_eq!(
        found(
            "MultiEdit",
            json!({ "file_path": file, "edits": [
                { "old_string": "a", "new_string": "b" },
                { "old_string": "c", "new_string": "console.log(c)" }
            ] })
        )
        .as_deref(),
        Some("console.log")
    );
    assert_eq!(
        found(
            "NotebookEdit",
            json!({ "notebook_path": file, "new_source": "console.log(n)" })
        )
        .as_deref(),
        Some("console.log")
    );
    assert_eq!(
        found(
            "Edit",
            json!({ "file_path": file, "old_string": "console.log(x)", "new_string": "log(x)" })
        ),
        None,
        "only new text counts"
    );
}

#[test]
fn text_checks_respect_applies_to() {
    let kind = CheckKind::TextForbid {
        pattern: r"console\.log".into(),
    };
    let write = |path: &str| json!({ "file_path": format!(r"{PROJECT}\{path}"), "content": "console.log(1)" });
    let scoped = compiled(kind.clone(), &["src/**"]);
    assert!(part(&scoped, "Write", write(r"src\app.ts")).is_some());
    assert_eq!(part(&scoped, "Write", write(r"scripts\build.ts")), None);
    let everywhere = compiled(kind, &[]);
    assert!(part(&everywhere, "Write", write(r"scripts\build.ts")).is_some());
}

#[test]
fn require_before_needs_first_before_each_then() {
    let check = compiled(
        CheckKind::RequireBefore {
            first: r"\bpnpm test\b".into(),
            then: r"\bgit commit\b".into(),
        },
        &[],
    );
    let mut order = OrderState::default();
    let breaks: Vec<Option<String>> = [
        "git commit -m a",
        "pnpm test",
        "git commit -m b",
        "git commit -m c",
    ]
    .iter()
    .map(|command| {
        let input = json!({ "command": command });
        check
            .check(
                &Call {
                    tool: "Bash",
                    input: &input,
                },
                Path::new(PROJECT),
                &mut order,
            )
            .map(|m| m.part)
    })
    .collect();
    assert_eq!(
        breaks,
        [
            Some("git commit".to_string()),
            None,
            None,
            Some("git commit".to_string())
        ]
    );
}

#[test]
fn require_before_reads_order_within_one_command() {
    let check = compiled(
        CheckKind::RequireBefore {
            first: r"\bpnpm test\b".into(),
            then: r"\bgit commit\b".into(),
        },
        &[],
    );
    let mut order = OrderState::default();
    let mut run = |command: &str| {
        let input = json!({ "command": command });
        check
            .check(
                &Call {
                    tool: "PowerShell",
                    input: &input,
                },
                Path::new(PROJECT),
                &mut order,
            )
            .is_some()
    };
    assert!(
        !run("pnpm test && git commit -m a"),
        "first comes before then"
    );
    assert!(run("git commit -m b && pnpm test"), "then comes first");
    assert!(
        !run("git commit -m c"),
        "the test at the end of the last command counts"
    );
}

#[test]
fn tools_follow_the_check_kind() {
    let tools = |kind| compiled(kind, &[]).tools().to_vec();
    assert_eq!(tools(bash("x")), COMMAND_TOOLS);
    assert_eq!(
        tools(CheckKind::RequireBefore {
            first: "a".into(),
            then: "b".into()
        }),
        COMMAND_TOOLS
    );
    assert_eq!(
        tools(CheckKind::PathForbid {
            glob: "a/**".into()
        }),
        [&EDIT_TOOLS[..], &["apply_patch"]].concat()
    );
    assert_eq!(
        tools(CheckKind::TextForbid {
            pattern: "x".into()
        }),
        [&EDIT_TOOLS[..], &["apply_patch"]].concat()
    );
}

#[test]
fn bad_patterns_are_explained_in_one_line() {
    let bad = |kind| match Compiled::new(&Check { kind, block: true }, &[]) {
        Ok(_) => panic!("accepted a bad pattern"),
        Err(err) => err.to_string(),
    };
    let regex = bad(bash("(npm"));
    assert!(
        regex.contains("(npm") && regex.contains("unclosed group"),
        "{regex}"
    );
    assert!(!regex.contains('\n'), "{regex}");
    let glob = bad(CheckKind::PathForbid {
        glob: "[migrations".into(),
    });
    assert!(
        glob.contains("[migrations") && !glob.contains('\n'),
        "{glob}"
    );
}

#[test]
fn checks_serialize_with_their_type() {
    let check = Check {
        kind: bash(r"\bnpm\b"),
        block: true,
    };
    let value = serde_json::to_value(&check).unwrap();
    assert_eq!(
        value,
        json!({ "type": "bash_forbid", "pattern": r"\bnpm\b", "block": true })
    );
    let back: Check =
        serde_json::from_value(json!({ "type": "path_forbid", "glob": "migrations/**" })).unwrap();
    assert_eq!(
        back,
        Check {
            kind: CheckKind::PathForbid {
                glob: "migrations/**".into()
            },
            block: false
        }
    );
}

#[test]
fn plain_words_become_patterns_and_back() {
    assert_eq!(plain_to_pattern("npm install"), r"\bnpm\s+install\b");
    assert_eq!(plain_to_pattern("console.log"), r"\bconsole\.log\b");
    assert_eq!(
        pattern_to_plain(r"\bnpm\s+install\b").as_deref(),
        Some("npm install")
    );
    assert_eq!(
        pattern_to_plain(r"\bconsole\.log\b").as_deref(),
        Some("console.log")
    );
    assert_eq!(pattern_to_plain("^rm -rf"), None);
    assert_eq!(pattern_to_plain(r"npm\d"), None);
}

#[test]
fn suggestions_come_from_the_rules_words() {
    assert_eq!(suggest("Use pnpm, never npm."), Some(bash(r"\bnpm\b")));
    assert_eq!(
        suggest("Never edit files in migrations/."),
        Some(CheckKind::PathForbid {
            glob: "migrations/**".into()
        })
    );
    assert_eq!(
        suggest("Run pnpm test before git commit."),
        Some(CheckKind::RequireBefore {
            first: plain_to_pattern("pnpm test"),
            then: plain_to_pattern("git commit"),
        })
    );
    assert_eq!(
        suggest("Never run `git push --force`."),
        Some(bash(&plain_to_pattern("git push --force")))
    );
    assert_eq!(suggest("Write clear commit messages."), None);
    assert_eq!(suggest("Don't use var in JavaScript."), None);
}

#[test]
fn plain_text_that_asks_for_a_forbidden_command_is_found() {
    let check = compiled(bash(r"\bnpm install\b"), &[]);
    let project = Path::new(PROJECT);
    assert_eq!(
        check
            .find_in_text("please run npm install to fix the lockfile", project)
            .as_deref(),
        Some("npm install")
    );
    assert_eq!(check.find_in_text("Use pnpm, never npm.", project), None);

    let text = compiled(
        CheckKind::TextForbid {
            pattern: r"console\.log".into(),
        },
        &["src/**"],
    );
    assert_eq!(
        text.find_in_text("Add a console.log to trace it.", project)
            .as_deref(),
        Some("console.log"),
        "plain text has no file, so applies_to doesn't narrow it"
    );
}

#[test]
fn plain_text_that_names_a_forbidden_path_is_found() {
    let check = compiled(
        CheckKind::PathForbid {
            glob: "migrations/**".into(),
        },
        &[],
    );
    let project = Path::new(PROJECT);
    let find = |text: &str| check.find_in_text(text, project);
    assert_eq!(
        find("To add a column, edit migrations/002.sql, then run the migrator.").as_deref(),
        Some("migrations/002.sql")
    );
    assert_eq!(
        find(r"Change `migrations\003.sql`.").as_deref(),
        Some("migrations/003.sql")
    );
    assert_eq!(find("Don't touch the migrations folder."), None);
    assert_eq!(find("Edit src/db.ts instead."), None);
    assert_eq!(
        find("See ../migrations/001.sql"),
        None,
        "paths that climb out of the project never match"
    );
}

#[test]
fn order_checks_find_nothing_in_plain_text() {
    let check = compiled(
        CheckKind::RequireBefore {
            first: plain_to_pattern("pnpm test"),
            then: plain_to_pattern("git commit"),
        },
        &[],
    );
    assert_eq!(
        check.find_in_text("just git commit it", Path::new(PROJECT)),
        None
    );
}
