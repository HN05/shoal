//! Ample memory, so that the tests decide what the queue admits, whatever
//! the memory of the machine running them.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::process::load::{MemoryLevels, MemoryReading, WorkLimit};
use shoal_daemon_base::Absent;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::protocol::ScopeMemory;

use super::Recorded;
use crate::daemon::Memory;

impl Memory for Recorded {
    fn read_memory(&self, _: &MemoryLevels, _: u64) -> Result<MemoryReading> {
        Ok(crate::capacity::ample_memory())
    }

    fn record_scope_memory<'a>(
        &'a self,
        id: &'a ExecutionId,
        memory: ScopeMemory,
    ) -> BoxFuture<'a, ()> {
        Absent.record_scope_memory(id, memory)
    }

    /// No swap on disk, so no test depends on the machine running it.
    fn disk_swap_free(&self) -> u64 {
        0
    }

    /// No room for pauses, so no test depends on the machine running it.
    fn pause_room(&self) -> u64 {
        0
    }

    /// No work slice limits the agents' work.
    fn work_limit(&self) -> Option<WorkLimit> {
        None
    }
}
