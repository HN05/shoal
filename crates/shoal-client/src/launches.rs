//! Requests that start an agent, the dialogue that settles a start first,
//! and how a caller enters a workspace it created without one.
use anyhow::Result;
use shoal_protocol::protocol::LaunchMethod;
use shoal_protocol::{
    launches::{
        Launch,
        placing::{Placing, Terminal},
        settling::{Dialogue, Settling},
    },
    protocol::LaunchAnswer,
    space_names::SpaceSelector,
};

use crate::connection::{Daemon, Prepared, request};

/// Start an agent as `launch` asks, and return where it starts once its
/// space has it, or the start that waits in the hub's pool.
pub async fn launch(daemon: &impl Daemon, launch: Launch) -> Result<LaunchAnswer> {
    launch_request(launch).send(daemon).await
}

/// What [`launch`] sends for `launch`, as the picker that chooses the space
/// it starts in judges it.
pub fn launch_request(launch: Launch) -> Prepared<LaunchAnswer> {
    let launch = Box::new(launch);
    Prepared::new(LaunchMethod::Launch { launch })
}

/// One round of the dialogue that settles `launch`: what the caller picks
/// next, or the settled start.
pub async fn settle(daemon: &impl Daemon, launch: Launch, dialogue: Dialogue) -> Result<Settling> {
    let launch = Box::new(launch);
    request(daemon, LaunchMethod::Settle { launch, dialogue }).await
}

/// How the caller whose terminal reports `terminal` enters `workspace`,
/// which `launch` created without an agent, or reopened when `reused`.
pub async fn entering(
    daemon: &impl Daemon,
    (workspace, reused): (SpaceSelector, bool),
    launch: Launch,
    terminal: Terminal,
) -> Result<Placing> {
    let launch = Box::new(launch);
    let method = LaunchMethod::Entering {
        workspace,
        reused,
        launch,
        terminal,
    };
    request(daemon, method).await
}

#[cfg(test)]
mod tests;
