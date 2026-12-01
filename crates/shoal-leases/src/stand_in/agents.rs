//! The agents a test records: every scoped caller is its space's agent.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::{callers::Caller, daemon::Agents, time::UnixTime};

impl Agents for Recorded {
    fn caller_agent<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Option<SpaceId>> {
        // Space 0, the user's, runs no agent.
        Box::pin(async move { caller.space_id.clone().unless_root() })
    }

    fn recorded_executions(&self) -> BoxFuture<'_, Result<HashSet<ExecutionId>>> {
        let executions = self.executions.lock().unwrap().clone();
        Box::pin(async move { Ok(executions) })
    }

    fn agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        let agents = self.agents.lock().unwrap().clone();
        Box::pin(async move { Ok(agents) })
    }

    fn asleep_agents(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, UnixTime>>> {
        let asleep = self.asleep.lock().unwrap().clone();
        Box::pin(async move { Ok(asleep) })
    }
}
