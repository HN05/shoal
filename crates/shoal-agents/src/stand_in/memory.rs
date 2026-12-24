use futures_util::future::BoxFuture;
use shoal_core::process::load::WorkLimit;
use shoal_daemon_base::Absent;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::protocol::ScopeMemory;

use super::Recorded;
use crate::daemon::Memory;

impl Memory for Recorded {
    fn record_scope_memory<'a>(
        &'a self,
        id: &'a ExecutionId,
        memory: ScopeMemory,
    ) -> BoxFuture<'a, ()> {
        Absent.record_scope_memory(id, memory)
    }

    /// No work slice limits the agents' work.
    fn work_limit(&self) -> Option<WorkLimit> {
        None
    }
}
