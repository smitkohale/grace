//! What runs beside the API, on addresses of its own: the Ollama proxy and
//! what the browser extension talks to (spec §8.7).

use super::{ApiOptions, Shared, extension};
use crate::config::Config;
use crate::ollama_chats::Tell;
use crate::ollama_proxy;
use crate::ollama_switch::Switch;
use std::net::SocketAddr;
use std::sync::Arc;

pub struct Beside {
    /// Where apps reach Ollama through Grace.
    pub proxy: SocketAddr,
    /// Where the browser extension looks for Grace.
    pub extension: SocketAddr,
    /// How the person gets a notification.
    pub tell: Tell,
    /// What the tray says while Grace looks for a moment (§8.9), and `None`
    /// once she's done.
    pub looking: Looking,
    /// The same as `tell`, for what the person can see in Grace's window
    /// already: how looking for a moment ended.
    pub ended: Tell,
}

pub type Looking = Arc<dyn Fn(Option<String>) + Send + Sync>;

impl Default for Beside {
    fn default() -> Beside {
        Beside {
            proxy: ollama_proxy::LISTEN,
            extension: SocketAddr::from(([127, 0, 0, 1], 24723)),
            tell: Arc::new(|notice| eprintln!("{}: {}", notice.title, notice.body)),
            looking: Arc::new(|_| {}),
            ended: Arc::new(|notice| eprintln!("{}: {}", notice.title, notice.body)),
        }
    }
}

impl Beside {
    pub(super) fn ollama(&self, opts: &ApiOptions) -> Switch {
        Switch::new(
            opts.grace_home.clone(),
            self.proxy,
            opts.discovery.ollama_addr,
            self.tell.clone(),
        )
    }
}

/// Starts what the person has switched on. What can't start says so on
/// Connections, and the rest of Grace works without it.
pub(super) fn start(state: &Shared) {
    let settling = state.ollama.settle();
    let proxy = Config::load(&state.opts.grace_home)
        .and_then(|config| state.ollama.follow(&config.ollama_proxy));
    drop(settling);
    if let Err(err) = proxy {
        eprintln!("Grace's Ollama proxy didn't start: {err:#}");
    }
    if let Err(err) = extension::start(state) {
        eprintln!("Grace isn't listening for the browser extension: {err:#}");
    }
}
