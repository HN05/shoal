//! Stops whose every wrapper listens, which the fixture records.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::execution_ids::ExecutionId;

use super::Recorded;
use crate::{
    daemon::{Proof, Stops},
    model::Execution,
    process::{execution::Processes, identity::Scan},
};

impl Stops for Recorded {
    fn ask_to_stop(
        &self,
        executions: Vec<ExecutionId>,
        _: shoal_protocol::agent_ends::EndCause,
    ) -> BoxFuture<'_, Vec<ExecutionId>> {
        self.0.asked_to_stop.lock().unwrap().extend(executions);
        self.0.acted.notify_waiters();
        Box::pin(async { Vec::new() })
    }

    fn stop_disconnected<'a>(
        &'a self,
        execution: &'a Execution,
        proof: Proof,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.stop_disconnected(execution, proof)
    }

    fn inspect_execution<'a>(
        &'a self,
        execution: &'a Execution,
        scan: &'a Scan,
    ) -> BoxFuture<'a, Result<Processes>> {
        Absent.inspect_execution(execution, scan)
    }

    fn forget_execution<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, Result<()>> {
        Absent.forget_execution(execution)
    }
}
