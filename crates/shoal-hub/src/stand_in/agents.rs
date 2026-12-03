//! A machine where no agent runs.
use std::collections::HashSet;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, callers::Caller};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{files::Attacher, model::RunningAgent};
use shoal_store::tree::OwnAgents;

use crate::daemon::Agents;

/// No agent runs here, waits to start or keeps a space.
pub(super) struct NoAgents;

impl Agents for NoAgents {
    fn attacher<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Attacher> {
        Absent.attacher(caller)
    }

    fn running_agents(&self) -> BoxFuture<'_, Result<Vec<RunningAgent>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn stoppable(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }

    fn working_agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }

    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>> {
        Box::pin(async { Ok(OwnAgents::default()) })
    }
}
