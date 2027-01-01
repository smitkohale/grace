//! `grace proxy ollama`: Ollama through Grace, from the terminal (spec §8.7).
//! The app has a switch for the same.

use anyhow::Result;
use clap::Subcommand;
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::ollama_chats::{self, Keeper, Notice};
use grace_core::ollama_proxy::{self, Options};
use std::sync::Arc;

#[derive(Subcommand)]
pub enum Action {
    /// Listen for apps that use Ollama until you press Ctrl+C.
    Ollama {
        /// Port on 127.0.0.1; 0 picks a free one.
        #[arg(long, default_value_t = ollama_proxy::LISTEN.port())]
        port: u16,
    },
    /// Let requests go to a model that runs on Ollama's computers.
    Allow { model: String },
    /// Refuse requests to a model that runs on Ollama's computers.
    Block { model: String },
}

pub fn run(action: Action) -> Result<()> {
    let env = DiscoveryEnv::from_system();
    let home = env.grace_home.clone();
    match action {
        Action::Ollama { port } => listen(&env, port),
        Action::Allow { model } => {
            ollama_chats::answer_about(&home, &model, Some(true))?;
            println!("Requests to {model} may leave this computer now.");
            Ok(())
        }
        Action::Block { model } => {
            ollama_chats::answer_about(&home, &model, Some(false))?;
            println!("Requests to {model} are refused now.");
            Ok(())
        }
    }
}

fn listen(env: &DiscoveryEnv, port: u16) -> Result<()> {
    let settings = Config::load(&env.grace_home)?.ollama_proxy;
    let mut listen = ollama_proxy::LISTEN;
    listen.set_port(port);
    let options = Options {
        listen,
        ollama: env.ollama_addr,
        allowed_origins: settings.pages,
        ..Options::default()
    };
    let keeper = Keeper::new(env.grace_home.clone(), Arc::new(say));
    let proxy = ollama_proxy::start(options, Arc::new(keeper))?;
    println!(
        "Apps can reach Ollama through Grace at http://{} now.",
        proxy.addr()
    );
    println!("Use that address in place of Ollama's. Press Ctrl+C to stop.");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(tokio::signal::ctrl_c())?;
    proxy.stop();
    Ok(())
}

fn say(notice: Notice) {
    println!("{}: {}", notice.title, notice.body);
    if let Some(model) = notice.cloud_model {
        println!("  grace proxy allow {model}   or   grace proxy block {model}");
    }
}
