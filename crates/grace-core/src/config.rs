//! Grace's settings in `~/.grace/config.toml`. People change them in the app;
//! anyone editing the file by hand keeps their comments and layout (toml_edit).

use crate::ToolId;
use crate::files;
use crate::ollama_chats::Settings as OllamaProxy;
use crate::providers::{Kind, Provider};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, value};

const HEADER: &str = "# Grace settings. You can change these in the Grace app.\n";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub onboarding_done: bool,
    pub redact_emails: bool,
    pub tools: BTreeMap<String, ToolConfig>,
    /// The AIs the person set up for Ask Grace, by ID. Their keys are in the
    /// system's keychain, never here.
    #[serde(default)]
    pub providers: BTreeMap<String, Provider>,
    /// The one that writes Grace's answers now. None at first.
    #[serde(default)]
    pub ai: Option<String>,
    /// The Ollama proxy: whether it's on, and who may use it for what.
    #[serde(default)]
    pub ollama_proxy: OllamaProxy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolConfig {
    pub enabled: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            onboarding_done: false,
            redact_emails: true,
            tools: BTreeMap::new(),
            providers: BTreeMap::new(),
            ai: None,
            ollama_proxy: OllamaProxy::default(),
        }
    }
}

impl Config {
    pub fn path(grace_home: &Path) -> PathBuf {
        grace_home.join("config.toml")
    }

    /// Loads settings; a missing file means defaults.
    pub fn load(grace_home: &Path) -> Result<Config> {
        let path = Self::path(grace_home);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Config::default()),
            Err(err) => {
                return Err(err).with_context(|| format!("couldn't read {}", path.display()));
            }
        };
        let doc: DocumentMut = text
            .parse()
            .with_context(|| format!("{} isn't valid TOML", path.display()))?;
        let mut config = Config::default();
        if let Some(done) = doc.get("onboarding_done").and_then(|item| item.as_bool()) {
            config.onboarding_done = done;
        }
        if let Some(redact) = doc.get("redact_emails").and_then(|item| item.as_bool()) {
            config.redact_emails = redact;
        }
        if let Some(tools) = doc.get("tools").and_then(|item| item.as_table_like()) {
            for (name, item) in tools.iter() {
                let enabled = item
                    .as_table_like()
                    .and_then(|table| table.get("enabled"))
                    .and_then(|enabled| enabled.as_bool());
                if let Some(enabled) = enabled {
                    config
                        .tools
                        .insert(name.to_string(), ToolConfig { enabled });
                }
            }
        }
        if let Some(ai) = doc.get("ai").and_then(|item| item.as_table_like()) {
            config.ai = ai.get("use").and_then(|item| item.as_str()).map(Into::into);
            let providers = ai.get("providers").and_then(|item| item.as_table_like());
            for (id, item) in providers.iter().flat_map(|table| table.iter()) {
                if let Some(provider) = provider(id, item) {
                    config.providers.insert(id.to_string(), provider);
                }
            }
        }
        config.ollama_proxy = OllamaProxy::read(&doc);
        Ok(config)
    }

    /// Saves settings, keeping everything else in the file as it was.
    pub fn save(&self, grace_home: &Path) -> Result<()> {
        std::fs::create_dir_all(grace_home)
            .with_context(|| format!("couldn't create {}", grace_home.display()))?;
        let path = Self::path(grace_home);
        let existing = files::text(&path)?;
        let mut doc: DocumentMut = match &existing {
            Some(text) => text
                .parse()
                .with_context(|| format!("{} isn't valid TOML", path.display()))?,
            None => DocumentMut::new(),
        };
        set_bool(&mut doc, "onboarding_done", self.onboarding_done);
        set_bool(&mut doc, "redact_emails", self.redact_emails);
        let tools = doc
            .entry("tools")
            .or_insert(toml_edit::table())
            .as_table_mut()
            .context("`tools` in config.toml must be a table")?;
        tools.set_implicit(true);
        for (name, tool) in &self.tools {
            let table = tools
                .entry(name)
                .or_insert(toml_edit::table())
                .as_table_mut()
                .with_context(|| format!("`tools.{name}` in config.toml must be a table"))?;
            set_bool(table, "enabled", tool.enabled);
        }
        self.save_ai(&mut doc)?;
        self.ollama_proxy.write(&mut doc)?;
        let mut text = doc.to_string();
        if existing.is_none() {
            text.insert_str(0, HEADER);
        }
        files::save(&path, text.as_bytes())
            .with_context(|| format!("couldn't save {}", path.display()))
    }
}

/// An AI in config.toml. One that isn't whole, or whose address Grace
/// wouldn't take, counts as none.
fn provider(id: &str, item: &toml_edit::Item) -> Option<Provider> {
    let table = item.as_table_like()?;
    let text = |key: &str| Some(table.get(key)?.as_str()?.trim().to_string());
    let provider = Provider {
        id: id.to_string(),
        kind: Kind::parse(&text("kind")?)?,
        address: crate::providers::checked_address(&text("address")?).ok()?,
        model: text("model")?,
        keyless: Kind::parse(&text("kind")?) == Some(Kind::Ollama)
            || table.get("keyless").and_then(|item| item.as_bool()) == Some(true),
    };
    // A preset's name stands for its own address, so it can't have another.
    let named =
        crate::providers::preset(id).is_none_or(|preset| preset.address == provider.address);
    (named && !provider.model.is_empty()).then_some(provider)
}

fn set_bool(table: &mut toml_edit::Table, key: &str, flag: bool) {
    set(table, key, flag);
}

/// Sets a value, keeping the comments and spacing around an existing one.
pub(crate) fn set(table: &mut toml_edit::Table, key: &str, new: impl Into<toml_edit::Value>) {
    match table.get_mut(key).and_then(|item| item.as_value_mut()) {
        Some(current) => {
            let decor = current.decor().clone();
            *current = new.into();
            *current.decor_mut() = decor;
        }
        None => table[key] = value(new),
    }
}

impl Config {
    /// The AI that writes Grace's answers, if there is one.
    pub fn provider(&self) -> Option<&Provider> {
        self.providers.get(self.ai.as_ref()?)
    }

    fn save_ai(&self, doc: &mut DocumentMut) -> Result<()> {
        if self.providers.is_empty() && self.ai.is_none() {
            doc.remove("ai");
            return Ok(());
        }
        let ai = doc
            .entry("ai")
            .or_insert(toml_edit::table())
            .as_table_mut()
            .context("`ai` in config.toml must be a table")?;
        match &self.ai {
            Some(id) => set(ai, "use", id.as_str()),
            None => {
                ai.remove("use");
            }
        }
        let providers = ai
            .entry("providers")
            .or_insert(toml_edit::table())
            .as_table_mut()
            .context("`ai.providers` in config.toml must be a table")?;
        providers.set_implicit(true);
        providers.retain(|id, _| self.providers.contains_key(id));
        for (id, provider) in &self.providers {
            let table = providers
                .entry(id)
                .or_insert(toml_edit::table())
                .as_table_mut()
                .with_context(|| format!("`ai.providers.{id}` in config.toml must be a table"))?;
            for (key, text) in [
                ("kind", provider.kind.as_str()),
                ("address", provider.address.as_str()),
                ("model", provider.model.as_str()),
            ] {
                set(table, key, text);
            }
            match provider.keyless && provider.kind != Kind::Ollama {
                true => set_bool(table, "keyless", true),
                false => {
                    table.remove("keyless");
                }
            }
        }
        Ok(())
    }

    /// Claude Code is on unless turned off; other tools are off until supported.
    pub fn tool_enabled(&self, tool: ToolId) -> bool {
        self.tools
            .get(tool.as_str())
            .map_or(tool == ToolId::ClaudeCode, |config| config.enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config, Config::default());
        assert!(config.tool_enabled(ToolId::ClaudeCode));
        assert!(!config.tool_enabled(ToolId::Codex));
    }

    #[test]
    fn settings_that_cant_be_read_are_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = Config::path(dir.path());
        std::fs::write(&path, b"# Caf\xe9\n").unwrap();
        assert!(Config::default().save(dir.path()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"# Caf\xe9\n");
    }

    #[test]
    fn config_roundtrip_keeps_comments() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            Config::path(dir.path()),
            "# my notes stay\nredact_emails = false # keep emails\n\n[tools.claude_code]\nenabled = true\n",
        )
        .unwrap();
        let mut config = Config::load(dir.path()).unwrap();
        assert!(!config.redact_emails);
        config.onboarding_done = true;
        config
            .tools
            .insert("claude_code".into(), ToolConfig { enabled: false });
        config.save(dir.path()).unwrap();

        let text = std::fs::read_to_string(Config::path(dir.path())).unwrap();
        assert!(text.contains("# my notes stay"), "{text}");
        assert!(text.contains("# keep emails"), "{text}");
        let reloaded = Config::load(dir.path()).unwrap();
        assert!(reloaded.onboarding_done);
        assert!(!reloaded.tool_enabled(ToolId::ClaudeCode));
    }

    #[test]
    fn the_ai_is_kept_changed_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let preset = crate::providers::preset("groq").unwrap();
        let groq = Provider::from_preset(preset, "a-model");
        let ollama = Provider::ollama(([127, 0, 0, 1], 11434).into(), "small:2b");
        let mut config = Config {
            providers: [("groq".into(), groq.clone()), ("ollama".into(), ollama)].into(),
            ai: Some("groq".into()),
            ..Config::default()
        };
        config.save(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), config);
        assert_eq!(config.provider(), Some(&groq));
        config.providers.remove("groq");
        config.ai = None;
        config.save(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), config);
        config.providers.clear();
        config.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(Config::path(dir.path())).unwrap();
        assert!(!text.contains("[ai"), "{text}");
    }

    #[test]
    fn an_ai_with_another_address_than_its_name_says_counts_as_none() {
        let dir = tempfile::tempdir().unwrap();
        for address in ["http://api.groq.com/openai/v1", "https://example.com/v1"] {
            let text = format!(
                "[ai]\nuse = \"groq\"\n[ai.providers.groq]\nkind = \"open_ai\"\naddress = \"{address}\"\nmodel = \"m\"\n"
            );
            std::fs::write(Config::path(dir.path()), text).unwrap();
            assert_eq!(Config::load(dir.path()).unwrap().provider(), None);
        }
    }

    #[test]
    fn saves_into_a_new_folder() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("new home");
        Config::default().save(&home).unwrap();
        let text = std::fs::read_to_string(Config::path(&home)).unwrap();
        assert!(text.starts_with("# Grace settings"));
    }
}
