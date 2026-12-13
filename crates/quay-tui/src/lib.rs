//! Quay's terminal client: it lays the core's view models out with ratatui
//! and sends the user's keys back as messages. `docs/design/quay.md`
//! describes Quay.
mod client;
mod draft;
mod input;
mod markdown;
mod pane;
mod panel;
mod platform;
mod shell;
mod terminal;
mod ui;

use anyhow::{Context as _, Result};
use shoal_client::connection::Connector;
use shoal_protocol::env::Environment;

/// Run the terminal client against the daemon `env` names, as the user,
/// until they quit.
pub fn run(env: &Environment) -> Result<()> {
    let connector = Connector::new(env)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("Could not start the runtime")?;
    let search_path = env.var_os("PATH").unwrap_or_default().to_owned();
    runtime.block_on(client::run(connector, search_path))
}
