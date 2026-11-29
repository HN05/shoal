//! The executions the daemon tracks: the agents a test runs.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::ProxyRetry;
use shoal_protocol::model::{Execution, RunningAgent};
use shoal_protocol::processes::Identity;
use shoal_store::tree::OwnAgents;

use crate::daemon::Executions;
use crate::stand_in::Recorded;

/// The agents a test runs, as the daemon tracks them.
impl Executions for Recorded {
    fn lock_connections(&self) -> BoxFuture<'_, Box<dyn Send + '_>> {
        Box::pin(async {
            let connections: Box<dyn Send + '_> = Box::new(self.connections.lock().await);
            connections
        })
    }

    /// The agents a test runs have no wrapper to connect.
    fn execution_connected<'a>(&'a self, _: &'a ExecutionId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    /// The agents a test runs have no wrapper.
    fn agent_wrappers(&self) -> BoxFuture<'_, Result<Vec<Identity>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Protection stops none of the agents a test runs.
    fn annotate_stops<'a>(&'a self, _: &'a mut [Execution]) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// The agents a test runs reach no proxy.
    fn proxy_retry(&self, _: &[Execution]) -> Option<ProxyRetry> {
        None
    }

    fn running_agents(&self) -> BoxFuture<'_, Result<Vec<RunningAgent>>> {
        let running = self.agents.running();
        Box::pin(async { Ok(running) })
    }

    fn turn_ended<'a>(
        &'a self,
        id: &'a SpaceId,
        runs: &'a (dyn Fn(&RunningAgent) -> bool + Send + Sync),
    ) -> BoxFuture<'a, Result<bool>> {
        Executions::turn_ended(&Absent, id, runs)
    }

    fn running_agent_workspaces(&self) -> BoxFuture<'_, Vec<SpaceId>> {
        let executions = self.agents.executions(None);
        Box::pin(async { executions.into_iter().map(|(space, _)| space).collect() })
    }

    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>> {
        let executions = self.agents.executions(None);
        Box::pin(async {
            Ok(OwnAgents::new(
                executions.into_iter().map(|(space, _)| space),
                [],
            ))
        })
    }
}
