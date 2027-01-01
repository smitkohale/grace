//! Turns the Ollama proxy on and off as the settings say. The app and
//! `grace serve` each have one.

use crate::ollama_chats::{Keeper, Settings, Tell};
use crate::ollama_proxy::{self, Options, Proxy};
use anyhow::{Result, bail};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub struct Switch {
    keeper: Arc<Keeper>,
    listen: SocketAddr,
    ollama: SocketAddr,
    now: Mutex<Now>,
    settling: Mutex<()>,
}

#[derive(Default)]
struct Now {
    /// The proxy, and the pages that may use it.
    running: Option<(Proxy, Vec<String>)>,
    /// Why it doesn't run, though it should.
    trouble: Option<String>,
}

impl Switch {
    pub fn new(grace_home: PathBuf, listen: SocketAddr, ollama: SocketAddr, tell: Tell) -> Switch {
        Switch {
            keeper: Arc::new(Keeper::new(grace_home, tell)),
            listen,
            ollama,
            now: Mutex::default(),
            settling: Mutex::default(),
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.listen
    }

    /// Hold this from reading or changing the settings until `follow` is done.
    /// Otherwise someone who read them just before could switch the proxy back.
    pub fn settle(&self) -> MutexGuard<'_, ()> {
        self.settling.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it runs, and if it should but doesn't, why.
    pub fn now(&self) -> (bool, Option<String>) {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        (now.running.is_some(), now.trouble.clone())
    }

    /// The cloud models that requests wait for.
    pub fn waiting(&self) -> Vec<String> {
        self.keeper.waiting()
    }

    /// Starts, stops or changes the proxy to fit the settings. When it
    /// couldn't start, calling this again tries again.
    pub fn follow(&self, settings: &Settings) -> Result<()> {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        now.trouble = None;
        if !settings.on {
            now.running = None;
            return Ok(());
        }
        if matches!(&now.running, Some((_, pages)) if *pages == settings.pages) {
            return Ok(());
        }
        // The old one has to give back the address first.
        now.running = None;
        let options = Options {
            listen: self.listen,
            ollama: self.ollama,
            allowed_origins: settings.pages.clone(),
            ..Options::default()
        };
        match ollama_proxy::start(options, self.keeper.clone()) {
            Ok(proxy) => {
                now.running = Some((proxy, settings.pages.clone()));
                Ok(())
            }
            Err(err) => {
                now.trouble = Some(err.to_string());
                Err(err)
            }
        }
    }
}

/// A web page's address as a browser names it: `http://localhost:3000`.
pub fn page(address: &str) -> Result<String> {
    let page = address.trim().trim_end_matches('/').to_lowercase();
    let host = page
        .strip_prefix("http://")
        .or_else(|| page.strip_prefix("https://"));
    let plain = |c: char| c.is_ascii_alphanumeric() || ".-_:[]".contains(c);
    if !host.is_some_and(|host| !host.is_empty() && host.chars().all(plain)) {
        bail!("“{address}” isn't the address of a page, such as http://localhost:3000.");
    }
    Ok(page)
}
