//! Letting an AI ask Grace (M4 Task 8): her entry in Claude Code's and Codex's
//! own settings, which hold much that isn't hers.

mod common;

use common::Fixture;
use grace_core::ToolId::{self, ClaudeCode, Codex};
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::hooks::Hooks;
use grace_core::{ask, changes, sidecar};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SETTINGS: &str = "# Mine\nmodel = \"gpt-6\"\n\n[mcp_servers.docs]\ncommand = \"docs.exe\"\n\n[projects.'C:\\x']\ntrust_level = \"trusted\"\n";

struct Setup {
    f: Fixture,
    env: DiscoveryEnv,
    hooks: Hooks,
}

fn setup() -> Setup {
    let f = Fixture::new();
    let home = f.dir.path().join("Test User");
    let env = DiscoveryEnv {
        grace_home: home.join(".grace"),
        path_dirs: vec![],
        local_app_data: None,
        claude_home: home.join(".claude"),
        codex_home: home.join(".codex"),
        gemini_home: home.join(".gemini"),
        ollama_addr: ([127, 0, 0, 1], 9).into(),
        opens_links: |_| false,
        home,
    };
    fs::create_dir_all(&env.claude_home).unwrap();
    fs::create_dir_all(&env.codex_home).unwrap();
    let cli = f.dir.path().join("grace-cli");
    fs::write(&cli, "#!/no/such/program\n").unwrap();
    let hooks = Hooks::new(&env, &Config::default(), Some(cli));
    let s = Setup { f, env, hooks };
    fs::write(s.file(ClaudeCode), theirs().to_string()).unwrap();
    fs::write(s.file(Codex), SETTINGS).unwrap();
    s
}

fn theirs() -> Value {
    json!({
        "oauthAccount": { "emailAddress": "someone@example.com" },
        "mcpServers": { "docs": { "command": "docs.exe" } },
        "numStartups": 12,
        "lastCost": 0.30000000000000004,
        "lastTotal": 123456789.12345679,
    })
}

impl Setup {
    fn file(&self, ai: ToolId) -> PathBuf {
        ask::settings_path(&self.env, ai)
    }

    fn text(&self, ai: ToolId) -> String {
        fs::read_to_string(self.file(ai)).unwrap()
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.text(ClaudeCode)).unwrap()
    }

    fn switch(&mut self, ai: ToolId, on: bool) -> Option<i64> {
        let made = ask::apply(&mut self.f.store, &self.env, &self.hooks, ai, on);
        let made = made.unwrap();
        assert_eq!(ask::is_on(&self.env, ai).unwrap(), on);
        made.group_id
    }

    fn undo(&mut self, group: i64) {
        changes::undo_group(&mut self.f.store, &self.env.grace_home, group).unwrap();
    }

    fn program(&self) -> String {
        let program = sidecar::installed_cli(&self.env.grace_home);
        program.to_string_lossy().into_owned()
    }
}

#[test]
fn claude_code_can_ask_grace_once_its_switched_on() {
    let mut s = setup();
    assert!(!ask::is_on(&s.env, ClaudeCode).unwrap());
    let before = s.text(ClaudeCode);
    let plan = ask::plan(&s.env, &s.hooks, ClaudeCode, true).unwrap();
    let change = &plan.changes[0];
    assert_eq!(change.file, ".claude.json");
    assert_eq!(
        change.summary,
        "Add Grace to Claude Code's settings, so it can look things up there"
    );
    // Only Grace's own words are shown: the file has the person's account.
    let shown = serde_json::to_string(&plan).unwrap();
    assert!(!shown.contains("someone@example.com"), "{shown}");
    assert!(change.after.contains("\"grace\""), "{}", change.after);
    assert_eq!(s.text(ClaudeCode), before, "a preview writes nothing");

    let group = s.switch(ClaudeCode, true).unwrap();
    let mut wanted = theirs();
    wanted["mcpServers"]["grace"] = json!({
        "type": "stdio",
        "command": s.program(),
        "args": ["mcp", "claude-code"],
        "env": {},
    });
    assert_eq!(s.json(), wanted);
    assert!(PathBuf::from(s.program()).is_file(), "the program is there");
    assert_eq!(s.switch(ClaudeCode, true), None, "nothing left to change");

    // The copy from before stays with Claude Code's, not in Grace's folder.
    let folder = fs::read_dir(s.env.claude_home.join("backups")).unwrap();
    let copies: Vec<PathBuf> = folder.map(|copy| copy.unwrap().path()).collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(fs::read_to_string(&copies[0]).unwrap(), before);
    assert!(!s.env.grace_home.join("backups").exists());
    let lock = s.file(ClaudeCode).with_file_name(".claude.json.lock");
    assert!(!lock.exists(), "the lock is given back");

    // Claude Code goes on writing, and Undo keeps that.
    let mut later = s.json();
    later["numStartups"] = json!(13);
    fs::write(s.file(ClaudeCode), later.to_string()).unwrap();
    s.undo(group);
    let mut wanted = theirs();
    wanted["numStartups"] = json!(13);
    assert_eq!(s.json(), wanted);
    assert!(!s.env.grace_home.join("backups").exists());
}

#[test]
fn codex_can_ask_grace_once_its_switched_on() {
    let mut s = setup();
    let group = s.switch(Codex, true).unwrap();
    let text = s.text(Codex);
    assert!(text.starts_with("# Mine\nmodel = \"gpt-6\"\n"), "{text}");
    let doc: toml_edit::DocumentMut = text.parse().unwrap();
    let entry = &doc["mcp_servers"]["grace"];
    assert_eq!(entry["command"].as_str(), Some(s.program().as_str()));
    let args: Vec<&str> = entry["args"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|arg| arg.as_str())
        .collect();
    assert_eq!(args, ["mcp", "codex"]);
    assert!(entry.get("env").is_none(), "nothing out of the usual");
    assert_eq!(
        doc["mcp_servers"]["docs"]["command"].as_str(),
        Some("docs.exe")
    );
    s.undo(group);
    assert_eq!(s.text(Codex), SETTINGS, "byte for byte");

    // Changed since: only Grace's part goes.
    let group = s.switch(Codex, true).unwrap();
    let text = s.text(Codex).replace("gpt-6", "gpt-7");
    fs::write(s.file(Codex), text).unwrap();
    s.undo(group);
    assert_eq!(s.text(Codex), SETTINGS.replace("gpt-6", "gpt-7"));

    // Switched off, and that undone.
    s.switch(Codex, true);
    let off = s.switch(Codex, false).unwrap();
    assert_eq!(s.text(Codex), SETTINGS.replace("gpt-6", "gpt-7"));
    s.undo(off);
    assert!(ask::is_on(&s.env, Codex).unwrap());
}

/// A server of someone else's with the same name isn't Grace's to change.
#[test]
fn leaves_what_isnt_hers() {
    let mut s = setup();
    let theirs = json!({ "mcpServers": { "grace": { "command": "x", "args": ["serve"] } } });
    fs::write(s.file(ClaudeCode), theirs.to_string()).unwrap();
    fs::write(
        s.file(Codex),
        "[mcp_servers.grace]\ncommand = \"x\"\nargs = []\n",
    )
    .unwrap();
    for ai in [ClaudeCode, Codex] {
        let before = s.text(ai);
        assert!(!ask::is_on(&s.env, ai).unwrap());
        let err = ask::apply(&mut s.f.store, &s.env, &s.hooks, ai, true).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!(
                "{} already has another server called “grace”, so Grace changed nothing.",
                ai.display_name()
            )
        );
        s.switch(ai, false);
        assert_eq!(s.text(ai), before);
    }
    // Servers can be on the web, and then there's no program to compare.
    for (ai, text) in [
        (
            ClaudeCode,
            r#"{"mcpServers":{"grace":{"type":"http","url":"https://x.test/mcp"}}}"#,
        ),
        (ClaudeCode, r#"{"mcpServers":{"grace":3}}"#),
        (
            Codex,
            "[mcp_servers.grace]\nurl = \"https://x.test/mcp\"\nenabled = false\n",
        ),
        (Codex, "[mcp_servers]\ngrace = 3\n"),
    ] {
        fs::write(s.file(ai), text).unwrap();
        let err = ask::apply(&mut s.f.store, &s.env, &s.hooks, ai, true).unwrap_err();
        assert!(err.to_string().contains("another server"), "{err}");
        assert!(!ask::is_there(&s.env, ai).unwrap());
        s.switch(ai, false);
        assert_eq!(s.text(ai), text);
    }
    for (ai, text) in [
        (ClaudeCode, "{ half"),
        (ClaudeCode, "[]"),
        (ClaudeCode, "{\"mcpServers\": 3}"),
        (Codex, "mcp_servers = "),
        (Codex, "mcp_servers = 3"),
    ] {
        fs::write(s.file(ai), text).unwrap();
        let err = ask::apply(&mut s.f.store, &s.env, &s.hooks, ai, true).unwrap_err();
        assert!(
            err.to_string().ends_with("so Grace changed nothing."),
            "{err}"
        );
        assert_eq!(s.text(ai), text);
    }
}

/// Both files can hold keys, so their copies don't go into Grace's folder.
#[test]
fn copies_of_their_settings_stay_beside_them() {
    let mut s = setup();
    for (ai, folder) in [
        (ClaudeCode, s.env.claude_home.join("backups")),
        (Codex, s.env.codex_home.join("grace-backups")),
    ] {
        let before = s.text(ai);
        s.switch(ai, true);
        let copies: Vec<_> = fs::read_dir(&folder).unwrap().collect();
        assert_eq!(copies.len(), 1);
        let copy = copies[0].as_ref().unwrap().path();
        assert_eq!(fs::read_to_string(copy).unwrap(), before);
    }
    assert!(!s.env.grace_home.join("backups").exists());
}

/// What the person set beside Grace's own words stays when she mends them.
#[test]
fn mending_her_entry_keeps_what_the_person_added() {
    let mut s = setup();
    let old =
        json!({ "command": "C:/old/grace.exe", "args": ["mcp", "claude-code"], "timeout": 9 });
    let text = json!({ "mcpServers": { "grace": old } });
    fs::write(s.file(ClaudeCode), text.to_string()).unwrap();
    s.switch(ClaudeCode, true).unwrap();
    let now = &s.json()["mcpServers"]["grace"];
    assert_eq!(now["timeout"], 9);
    assert_eq!(now["command"], s.program());
}

/// Claude Code writes the file every few seconds, and holds a lock meanwhile.
#[test]
fn waits_while_claude_code_writes_its_settings() {
    let mut s = setup();
    let file = s.file(ClaudeCode);
    let lock = file.with_file_name(".claude.json.lock");
    fs::create_dir(&lock).unwrap();
    let writer = std::thread::spawn({
        let lock = lock.clone();
        move || {
            std::thread::sleep(Duration::from_millis(300));
            let mut text = theirs();
            text["numStartups"] = json!(99);
            fs::write(file, text.to_string()).unwrap();
            fs::remove_dir(lock).unwrap();
        }
    });
    let started = Instant::now();
    s.switch(ClaudeCode, true);
    writer.join().unwrap();
    assert!(started.elapsed() >= Duration::from_millis(250));
    assert_eq!(s.json()["numStartups"], 99, "what it wrote is still there");

    fs::create_dir(&lock).unwrap();
    let err = ask::apply(&mut s.f.store, &s.env, &s.hooks, ClaudeCode, false).unwrap_err();
    assert_eq!(
        err.to_string(),
        "Claude Code is busy with its settings, so Grace changed nothing. Try again in a moment."
    );
    assert!(ask::is_on(&s.env, ClaudeCode).unwrap());
}

#[test]
fn finds_claude_codes_file_where_the_person_moved_it() {
    let mut s = setup();
    s.env.claude_home = s.f.dir.path().join("moved");
    fs::create_dir_all(&s.env.claude_home).unwrap();
    s.switch(ClaudeCode, true);
    assert_eq!(
        s.file(ClaudeCode),
        s.env.claude_home.join(".claude.json"),
        "in the folder itself"
    );
    assert_eq!(s.json()["mcpServers"]["grace"]["args"][0], "mcp");
}

/// Grace goes, so nothing may still start her.
#[test]
fn takes_herself_out_everywhere() {
    let mut s = setup();
    s.switch(ClaudeCode, true);
    s.switch(Codex, true);
    for gone in [false, true] {
        for ai in [ClaudeCode, Codex] {
            let made = ask::remove(&mut s.f.store, &s.env, ai).unwrap();
            assert_eq!(made.is_none(), gone);
        }
    }
    assert_eq!(s.json(), theirs());
    assert_eq!(s.text(Codex), SETTINGS);
}

/// Codex passes on little of what the person set, so the entry says it.
#[test]
fn codex_finds_folders_the_person_moved() {
    let mut s = setup();
    s.env.grace_home = s.f.dir.path().join("my grace");
    s.env.codex_home = s.f.dir.path().join("my codex");
    let cli = s.hooks.cli.clone();
    s.hooks = Hooks::new(&s.env, &Config::default(), cli);
    s.switch(Codex, true);
    let doc: toml_edit::DocumentMut = s.text(Codex).parse().unwrap();
    let env = &doc["mcp_servers"]["grace"]["env"];
    let path = |folder: &PathBuf| Some(folder.display().to_string());
    let set = |name: &str| env[name].as_str().map(String::from);
    assert_eq!(set("GRACE_HOME"), path(&s.env.grace_home));
    assert_eq!(set("CODEX_HOME"), path(&s.env.codex_home));
}

/// Someone switched it off in Codex, and gave it more time.
#[test]
fn switches_an_entry_back_on_and_keeps_the_rest_of_it() {
    let mut s = setup();
    s.switch(Codex, true);
    let args = "args = [\"mcp\", \"codex\"]\n";
    let more = format!("{args}enabled = false\ntool_timeout_sec = 90\n");
    let text = s.text(Codex).replace(args, &more);
    fs::write(s.file(Codex), &text).unwrap();
    assert!(!ask::is_on(&s.env, Codex).unwrap());
    s.switch(Codex, true);
    assert_eq!(s.text(Codex), text.replace("enabled = false\n", ""));
}

/// Codex wrote its settings again before the undo, so the file can't go back
/// byte for byte. What she changed still does.
#[test]
fn undo_puts_back_what_was_there_after_more_was_written() {
    for off in [false, true] {
        let mut s = setup();
        s.switch(Codex, true);
        let old = match off {
            true => s.text(Codex).replace(
                "[mcp_servers.grace]\n",
                "[mcp_servers.grace]\nenabled = false\n",
            ),
            false => s.text(Codex).replace(&s.program(), "C:/old/grace.exe"),
        };
        assert_ne!(old, s.text(Codex));
        fs::write(s.file(Codex), &old).unwrap();
        let group = s.switch(Codex, true).unwrap();
        assert!(!s.text(Codex).contains("C:/old/grace.exe"));
        fs::write(s.file(Codex), s.text(Codex) + "[features]\nnew = true\n").unwrap();
        changes::undo_group(&mut s.f.store, &s.env.grace_home, group).unwrap();
        let now = s.text(Codex);
        assert!(now.contains("[features]"), "{now}");
        match off {
            true => assert!(!ask::is_on(&s.env, Codex).unwrap(), "{now}"),
            false => assert!(now.contains("C:/old/grace.exe"), "{now}"),
        }
    }
}
