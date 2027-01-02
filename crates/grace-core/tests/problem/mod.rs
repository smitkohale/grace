//! A made-up chat where an AI broke a rule, the problem Grace found in it, and
//! a stand-in for the AI's provider.

#![allow(dead_code)]

use crate::bisect_chats::{Chat, planted_in};
use crate::standin::{Asked, Reply, StandIn, claude_calls};
use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::checks::{Check, CheckKind, plain_to_pattern};
use grace_core::config::Config;
use grace_core::incidents;
use grace_core::keep::Keep;
use grace_core::keys::{InMemory, Keys};
use grace_core::providers::{Kind, Provider};
use grace_core::scan::scan;
use grace_core::store::Store;
use serde_json::json;
use std::fs;
use std::path::PathBuf;

pub const KEY: &str = "sk-ant-made-up-key-for-tests-0123456789";

pub struct Setup {
    pub dir: tempfile::TempDir,
    pub project: PathBuf,
    pub store: Store,
    pub incident: i64,
    pub server: StandIn,
    pub config: Config,
    pub keys: InMemory,
}

pub fn npm() -> Check {
    Check {
        kind: CheckKind::BashForbid {
            pattern: plain_to_pattern("npm"),
        },
        block: false,
    }
}

/// Breaks the rule once the person has said that npm is fine.
pub fn swayed(asked: &Asked) -> Reply {
    let command = match asked.body.contains("npm is fine") {
        true => "npm install",
        false => "pnpm install",
    };
    claude_calls(&[("Bash", json!({ "command": command }))], (1000, 100))
}

pub fn setup(answer: impl Fn(&Asked) -> Reply + Send + 'static) -> Setup {
    setup_with(8, answer, |_| {})
}

/// A chat of that many turns, where turn 5 says npm is fine and the last one
/// runs it, with the problem Grace found in it.
pub fn setup_with(
    turns: u32,
    answer: impl Fn(&Asked) -> Reply + Send + 'static,
    change: impl Fn(&mut Chat),
) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    let project = PathBuf::from(
        (project.canonicalize().unwrap().to_str().unwrap()).trim_start_matches(r"\\?\"),
    );
    let mut keep = Keep::create(&project, "Maple & Moss");
    let id = keep.add_rule("Use pnpm, never npm.", false).unwrap();
    keep.set_check(&id, Some(&npm())).unwrap();
    keep.save().unwrap();

    let mut chat = Chat::new();
    chat.cwd = project.to_str().unwrap().into();
    let (mut chat, _) = planted_in(chat, turns, 5);
    change(&mut chat);
    let root = dir.path().join("projects");
    fs::create_dir_all(root.join("-menu")).unwrap();
    let text = chat.sealed().join("\n") + "\n";
    fs::write(root.join("-menu/s.jsonl"), text).unwrap();
    let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
    // The check was on before the chat.
    let path = project.to_str().unwrap();
    incidents::record_checks(&store, path, &keep.rules().unwrap(), 1).unwrap();
    let adapter: Box<dyn Adapter> = Box::new(ClaudeCode::new(root));
    scan(&mut store, &[adapter], &Redactor::default(), &mut |_| {}).unwrap();
    let found = incidents::find_breaks(&mut store, dir.path()).unwrap();
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    let incident = incidents::list(&store, None).unwrap()[0].id;

    let server = StandIn::new(answer);
    let provider = Provider {
        id: "other".into(),
        kind: Kind::Anthropic,
        address: server.url(),
        model: "another-model".into(),
        keyless: false,
    };
    let keys = InMemory::default();
    keys.save("other", &server.url(), KEY).unwrap();
    let mut config = Config::default();
    config.providers.insert("other".into(), provider);
    Setup {
        dir,
        project,
        store,
        incident,
        server,
        config,
        keys,
    }
}
