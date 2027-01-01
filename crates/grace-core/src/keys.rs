//! API keys, kept in the system's own keychain and nowhere else (spec §8.6,
//! R8): Credential Manager on Windows, Keychain on a Mac, Secret Service on
//! Linux. Each key is kept together with the address it was saved for, so a
//! changed config.toml can't send it somewhere else.

use crate::paths;
use anyhow::{Result, bail};
use keyring_core::{Entry, Error};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, PoisonError};

/// How the keychain names Grace's entries.
const SERVICE: &str = "Grace";
/// Longer than any real key. The Windows keychain holds 2,560 bytes.
const LONGEST: usize = 1000;

/// Where keys are kept.
pub trait Keys: Send + Sync {
    /// The key saved for this provider at this address.
    fn get(&self, provider: &str, address: &str) -> Result<Option<Key>>;
    fn save(&self, provider: &str, address: &str, key: &str) -> Result<()>;
    /// Removing one that isn't there is fine.
    fn remove(&self, provider: &str) -> Result<()>;
}

/// An API key. Printing it, also in an error or a log, never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    pub fn new(key: &str) -> Result<Key> {
        let key = key.trim();
        if key.is_empty() {
            bail!("Paste the key first.");
        }
        if key.len() > LONGEST || !key.chars().all(|c| c.is_ascii_graphic()) {
            bail!(
                "That doesn't look like an API key. Copy it again, without spaces or line breaks."
            );
        }
        Ok(Key(key.to_string()))
    }

    /// The key itself, only for the request that needs it.
    pub(crate) fn reveal(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(hidden)")
    }
}

/// The keys Grace uses here: the system's keychain, or in a test's own home,
/// ones that are gone when the program ends.
pub fn here() -> &'static dyn Keys {
    static TEST: OnceLock<InMemory> = OnceLock::new();
    match paths::is_test_home() {
        true => TEST.get_or_init(InMemory::default),
        false => &System,
    }
}

/// The system's keychain.
pub struct System;

fn together(address: &str, key: &Key) -> String {
    format!("{address}\n{}", key.0)
}

fn apart(kept: &str, address: &str) -> Option<Key> {
    let (saved_for, key) = kept.split_once('\n')?;
    (saved_for == address).then(|| Key(key.to_string()))
}

impl System {
    fn entry(provider: &str) -> Result<Entry> {
        static READY: OnceLock<bool> = OnceLock::new();
        if !*READY.get_or_init(|| use_system_store().is_ok()) {
            bail!("{NO_KEYCHAIN}");
        }
        Entry::new(SERVICE, provider).map_err(plain)
    }
}

const NO_KEYCHAIN: &str = "Grace can't reach this computer's keychain, so she can't keep a key safe. \
     On Linux, install and unlock GNOME Keyring or KWallet, then try again.";

/// The keychain's own errors can hold what was being saved, so they never go
/// further than this.
fn plain(err: Error) -> anyhow::Error {
    match err {
        Error::NoStorageAccess(_) => anyhow::anyhow!(
            "Your keychain is locked, or said no to Grace. Unlock it, then try again."
        ),
        Error::NoEntry => anyhow::anyhow!("There's no key saved."),
        _ => anyhow::anyhow!("{NO_KEYCHAIN}"),
    }
}

impl Keys for System {
    fn get(&self, provider: &str, address: &str) -> Result<Option<Key>> {
        match Self::entry(provider)?.get_password() {
            Ok(kept) => Ok(apart(&kept, address)),
            Err(Error::NoEntry) => Ok(None),
            Err(err) => Err(plain(err)),
        }
    }

    fn save(&self, provider: &str, address: &str, key: &str) -> Result<()> {
        let kept = together(address, &Key::new(key)?);
        Self::entry(provider)?.set_password(&kept).map_err(plain)
    }

    fn remove(&self, provider: &str) -> Result<()> {
        match Self::entry(provider)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(err) => Err(plain(err)),
        }
    }
}

fn use_system_store() -> keyring_core::Result<()> {
    #[cfg(windows)]
    keyring_core::set_default_store(windows_native_keyring_store::Store::new()?);
    #[cfg(target_os = "macos")]
    keyring_core::set_default_store(apple_native_keyring_store::keychain::Store::new()?);
    #[cfg(target_os = "linux")]
    keyring_core::set_default_store(zbus_secret_service_keyring_store::Store::new()?);
    Ok(())
}

/// Keys that are never written anywhere, for tests.
#[derive(Default)]
pub struct InMemory(Mutex<BTreeMap<String, String>>);

impl InMemory {
    fn kept(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Keys for InMemory {
    fn get(&self, provider: &str, address: &str) -> Result<Option<Key>> {
        let kept = self.kept();
        Ok(kept.get(provider).and_then(|kept| apart(kept, address)))
    }

    fn save(&self, provider: &str, address: &str, key: &str) -> Result<()> {
        let kept = together(address, &Key::new(key)?);
        self.kept().insert(provider.to_string(), kept);
        Ok(())
    }

    fn remove(&self, provider: &str) -> Result<()> {
        self.kept().remove(provider);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_belongs_to_the_address_it_was_saved_for() {
        let keys = InMemory::default();
        keys.save("groq", "https://api.groq.com/openai/v1", " gsk_example \n")
            .unwrap();
        let key = keys.get("groq", "https://api.groq.com/openai/v1").unwrap();
        assert_eq!(key.as_ref().unwrap().reveal(), "gsk_example");
        assert!(!format!("{key:?}").contains("gsk_example"));
        assert_eq!(keys.get("groq", "https://example.com/v1").unwrap(), None);
        keys.remove("groq").unwrap();
        keys.remove("groq").unwrap();
        assert_eq!(
            keys.get("groq", "https://api.groq.com/openai/v1").unwrap(),
            None
        );
    }

    #[test]
    fn a_key_with_a_line_break_or_nothing_in_it_is_refused() {
        for bad in ["", "  ", "two words", "a\nb", "schlüssel"] {
            assert!(Key::new(bad).is_err(), "{bad:?}");
        }
    }

    /// Asks this computer's real keychain, with an entry of its own.
    /// Run by hand and in CI: `cargo test -p grace-core keychain -- --ignored`.
    #[test]
    #[ignore = "uses the real keychain"]
    fn the_real_keychain_saves_reads_replaces_and_removes() {
        let name = "grace-test-entry";
        let address = "https://example.com/v1";
        System.save(name, address, "first").unwrap();
        System.save(name, address, "second").unwrap();
        let read = System.get(name, address).unwrap();
        System.remove(name).unwrap();
        assert_eq!(read.unwrap().reveal(), "second");
        assert_eq!(System.get(name, address).unwrap(), None);
    }
}
