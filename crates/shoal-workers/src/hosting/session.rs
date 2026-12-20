use shoal_ids::execution_ids::ExecutionId;
use std::ffi::OsString;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    executions::TrackedAgent, launches::LaunchSource, space_names::SpaceSelector,
};

use super::{Caller, close_here_when_done, record_owned_here};
use crate::sessions::HostName;

pub struct Session {
    pub space: SpaceId,
    pub agent: TrackedAgent,
    pub host: HostName,
    pub close_in: Option<HostName>,
    pub restores: Vec<ExecutionId>,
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
