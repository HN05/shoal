//! The agents a test records: every scoped caller is its space's agent.
use std::collections::HashSet;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::{
    callers::Caller,
    daemon::{Agents, Sleeper},
};

impl Agents for Recorded {
    fn caller_agent<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Option<SpaceId>> {
        Box::pin(async move { Some(caller.space_id.clone()) })
    }

    fn recorded_executions(&self) -> BoxFuture<'_, Result<HashSet<ExecutionId>>> {
        let executions = self.executions.lock().unwrap().clone();
        Box::pin(async move { Ok(executions) })
    }

    fn agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        let agents = self.agents.lock().unwrap().clone();
        Box::pin(async move { Ok(agents) })
    }

    /// Every asleep agent yields to every request.
    fn sleepers<'a>(&'a self, _: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Sleeper>>> {
        let sleepers = self.sleepers.lock().unwrap().clone();
        Box::pin(async move { Ok(sleepers) })
    }
}
