//! Tool discovery with a hand-built environment.

mod agy;

use grace_core::config::{Config, ToolConfig};
use grace_core::discover::{DiscoveryEnv, doctor, readers};
use grace_core::{ToolId, scan};
use std::fs;
use std::net::SocketAddr;
use std::path::Path;

fn env_for(root: &Path) -> DiscoveryEnv {
    let home = root.join("Test User");
    DiscoveryEnv {
        grace_home: root.join("grace"),
        path_dirs: vec![root.join("empty")],
        local_app_data: Some(root.join("local")),
        claude_home: home.join(".claude"),
        codex_home: home.join(".codex"),
        gemini_home: home.join(".gemini"),
        ollama_addr: SocketAddr::from(([127, 0, 0, 1], 9)),
        opens_links: |_| false,
        home,
    }
}

#[test]
fn doctor_reports_missing_tools() {
    let dir = tempfile::tempdir().unwrap();
    let report = doctor(&env_for(dir.path()));
    assert_eq!(report.tools.len(), 5);
    assert!(report.tools.iter().all(|t| !t.found), "{:#?}", report.tools);
    assert!(!report.grace_home_exists);
    let claude = &report.tools[0];
    assert_eq!(claude.tool, ToolId::ClaudeCode);
    assert_eq!(claude.sessions, None);
    assert!(claude.data_dir.as_deref().unwrap().ends_with("projects"));
}

#[test]
fn doctor_finds_claude_codex_antigravity() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path());
    let project = env.claude_home.join("projects").join("p");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("a.jsonl"),
        "{\"type\":\"user\",\"version\":\"2.1.330\"}\n",
    )
    .unwrap();
    fs::create_dir_all(env.codex_home.join("sessions/2026/11/27")).unwrap();
    fs::create_dir_all(env.gemini_home.join("antigravity")).unwrap();

    let report = doctor(&env);
    let found: Vec<_> = report
        .tools
        .iter()
        .filter(|t| t.found)
        .map(|t| t.tool)
        .collect();
    assert_eq!(
        found,
        [ToolId::ClaudeCode, ToolId::Codex, ToolId::Antigravity]
    );
    assert_eq!(report.tools[0].sessions, Some(1));
    assert_eq!(report.tools[0].version.as_deref(), Some("2.1.330"));
    assert_eq!(report.tools[1].sessions, Some(0));
}

#[test]
fn doctor_never_opens_credential_files() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path());
    let sessions = env.codex_home.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    // Named like a rollout, but it's a credential file: discovery must skip its content.
    fs::write(env.codex_home.join("auth.json"), "{\"token\":\"SENTINEL\"}").unwrap();
    let report = doctor(&env);
    let json = serde_json::to_string(&report).unwrap();
    assert!(!json.contains("SENTINEL"));
}

#[test]
fn doctor_counts_the_codex_chats_grace_can_read() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path());
    let day = env.codex_home.join("sessions/2026/12/29");
    let archive = env.codex_home.join("archived_sessions");
    fs::create_dir_all(&day).unwrap();
    fs::create_dir_all(&archive).unwrap();
    let name =
        |n: u32| format!("rollout-2026-12-29T14-30-00-01a2c000-0000-7000-8000-00000000000{n}");
    let header = |thread: &str| {
        let header = serde_json::json!({
            "type": "session_meta",
            "payload": { "cli_version": "0.180.0", "source": "vscode", "thread_source": thread },
        });
        format!("{header}\n")
    };
    fs::write(day.join(name(1) + ".jsonl"), header("user")).unwrap();
    fs::write(archive.join(name(2) + ".jsonl"), header("user")).unwrap();
    fs::write(day.join(name(3) + ".jsonl"), header("subagent")).unwrap();
    fs::write(day.join(name(4) + ".jsonl.zst"), "compressed").unwrap();

    let codex = doctor(&env).tools.remove(1);
    assert_eq!(codex.tool, ToolId::Codex);
    assert_eq!(codex.sessions, Some(2));
    assert_eq!(codex.version.as_deref(), Some("0.180.0"));
    assert!(codex.readable_now);
    assert_eq!(codex.compressed, 1);
    let notes = codex.notes.join("\n");
    assert!(notes.contains("1 chat is compressed"), "{notes}");

    let codex = readers(&env, &Config::default()).remove(1);
    assert_eq!((codex.tool, codex.compressed), (ToolId::Codex, 1));
    let folder = env.codex_home.join("sessions");
    assert_eq!(codex.folder, folder.display().to_string());
}

/// Home offers to read a tool that's here, until the person decides.
#[test]
fn offers_a_tool_until_the_person_decides() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path());
    let mut config = Config::default();
    let about = |config: &Config| -> Vec<(ToolId, [bool; 3])> {
        let all = readers(&env, config).into_iter();
        all.map(|one| (one.tool, [one.found, one.on, one.offer]))
            .collect()
    };
    let (claude, codex) = (ToolId::ClaudeCode, ToolId::Codex);
    let antigravity = ToolId::Antigravity;
    let none = [false, false, false];
    assert_eq!(
        about(&config),
        [
            (claude, [false, true, false]),
            (codex, none),
            (antigravity, none)
        ]
    );

    // Only its extension for VS Code is here so far.
    let extensions = env.home.join(".vscode").join("extensions");
    fs::create_dir_all(extensions.join("openai.chatgpt-26.1218.51550-win32-x64")).unwrap();
    assert_eq!(about(&config)[1], (codex, [true, false, true]));
    for enabled in [false, true] {
        let choice = ToolConfig { enabled };
        config.tools.insert(codex.as_str().to_string(), choice);
        assert_eq!(about(&config)[1], (codex, [true, enabled, false]));
    }
    fs::create_dir_all(env.gemini_home.join("antigravity-ide")).unwrap();
    assert_eq!(about(&config)[2], (antigravity, [true, false, true]));
}

/// The app, the CLI and the IDE each have a folder of their own.
#[test]
fn doctor_names_every_antigravity_folder_and_counts_its_chats() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path());
    let gemini = &env.gemini_home;
    let button = || vec![agy::you("Add a blue button"), agy::said("Done.", &[])];
    agy::chat(1, button()).write(&gemini.join("antigravity"));
    agy::chat(2, button()).write(&gemini.join("antigravity-cli"));
    agy::chat(3, button()).write_log(&gemini.join("antigravity-ide"));
    fs::create_dir_all(gemini.join("antigravity-unified-session")).unwrap();

    let found = doctor(&env).tools.remove(2);
    assert_eq!(found.tool, ToolId::Antigravity);
    assert!(found.found && found.readable_now);
    assert_eq!(found.sessions, Some(3));
    let folders = found.data_dir.unwrap();
    let folder = |name: &str| gemini.join(name).display().to_string();
    let here = ["antigravity", "antigravity-cli", "antigravity-ide"].map(folder);
    assert_eq!(folders, here.join(", "));
    assert_eq!(
        found.notes,
        ["Found Antigravity's app, CLI and IDE."],
        "nothing about a later update"
    );
    let reader = readers(&env, &Config::default()).remove(2);
    assert_eq!(reader.folder, folders);
}

/// Codex is a new folder for Grace to read, so she waits to be asked.
#[test]
fn reads_and_watches_only_the_tools_switched_on() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_for(dir.path());
    let mut config = Config::default();
    let tools = |config: &Config| -> Vec<ToolId> {
        let adapters = scan::adapters_for(config, &env);
        adapters.iter().map(|adapter| adapter.tool()).collect()
    };
    let claude = env.claude_home.join("projects");
    assert_eq!(tools(&config), [ToolId::ClaudeCode]);
    assert_eq!(
        scan::folders_for(&config, &env),
        std::slice::from_ref(&claude)
    );

    let on = ToolConfig { enabled: true };
    config.tools.insert(ToolId::Codex.as_str().to_string(), on);
    assert_eq!(tools(&config), [ToolId::ClaudeCode, ToolId::Codex]);
    let codex = ["sessions", "archived_sessions", "memories", "memories_v2"];
    let codex = codex.map(|name| env.codex_home.join(name));
    let both = [vec![claude], codex.to_vec()].concat();
    assert_eq!(scan::folders_for(&config, &env), both);

    let on = ToolConfig { enabled: true };
    let antigravity = ToolId::Antigravity;
    config.tools.insert(antigravity.as_str().to_string(), on);
    assert_eq!(
        tools(&config),
        [ToolId::ClaudeCode, ToolId::Codex, antigravity]
    );
    let chats = env
        .gemini_home
        .join("antigravity-ide")
        .join("conversations");
    assert!(scan::folders_for(&config, &env).contains(&chats));
}
