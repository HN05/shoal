//! The session worker a host runs in the place it opens for a tracked
//! agent's session.
use shoal_ids::execution_ids::ExecutionId;
use std::ffi::OsString;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    executions::TrackedAgent, launches::LaunchSource, space_names::SpaceSelector,
};

use super::{Caller, close_here_when_done, record_owned_here};
use crate::sessions::HostName;

/// A tracked agent's session in the place a host opened for it.
pub struct Session {
    pub space: SpaceId,
    pub agent: TrackedAgent,
    /// The host that opened the place.
    pub host: HostName,
    /// The host whose place closes once the workspace is done, if it does.
    pub close_in: Option<HostName>,
    /// The executions whose saved agents and commands it restores.
    pub restores: Vec<ExecutionId>,
    /// Whether the user restored the agent by hand.
    pub manual: bool,
    pub command: Vec<OsString>,
}

pub async fn run_session(caller: Caller<'_>, session: Session) -> Result<i32> {
    let Session {
        space,
        agent,
        host,
        close_in,
        restores,
        manual,
        command,
    } = session;
    record_owned_here(caller, host, &space).await;
    if let Some(host) = close_in {
        close_here_when_done(caller, host, &space).await;
    }
    let selector = SpaceSelector::Id(space);
    if restores.is_empty() {
        return crate::execution::run(caller, selector, command, Some(agent)).await;
    }
    let source = manual.then_some(LaunchSource::Manual);
    crate::execution::run_recovery(caller, selector, command, agent, (restores, source)).await
}
