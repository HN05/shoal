//! Requests that start an agent, and the dialogue that settles a start
//! first.
use anyhow::Result;
use shoal_protocol::protocol::LaunchMethod;
use shoal_protocol::{
    launches::{
        Launch,
        settling::{Dialogue, Settling},
    },
    protocol::Launched,
};

use crate::connection::{Daemon, Prepared, request};

/// Start an agent as `launch` asks, and return where it starts once its
/// space has it.
pub async fn launch(daemon: &impl Daemon, launch: Launch) -> Result<Launched> {
    launch_request(launch).send(daemon).await
}

/// What [`launch`] sends for `launch`, as the picker that chooses the space
/// it starts in judges it.
pub fn launch_request(launch: Launch) -> Prepared<Launched> {
    let launch = Box::new(launch);
    Prepared::new(LaunchMethod::Launch { launch })
}

/// One round of the dialogue that settles `launch`: what the caller picks
/// next, or the settled start.
pub async fn settle(daemon: &impl Daemon, launch: Launch, dialogue: Dialogue) -> Result<Settling> {
    let launch = Box::new(launch);
    request(daemon, LaunchMethod::Settle { launch, dialogue }).await
}

#[cfg(test)]
mod tests;
