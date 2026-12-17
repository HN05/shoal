//! The memory agents' work takes.
use crate::daemon::Manager;
use crate::process::load::{self, MemoryLevels, MemoryReading, WorkLimit};
use crate::protocol::ScopeMemory;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Memory;
use shoal_ids::execution_ids::ExecutionId;

impl Memory for Manager {
    fn record_scope_memory<'a>(
        &'a self,
        id: &'a ExecutionId,
        memory: ScopeMemory,
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.record_scope_memory(id, memory))
    }

    fn work_limit(&self) -> Option<WorkLimit> {
        self.work_limit()
    }

    fn read_memory(&self, levels: &MemoryLevels, set_aside: u64) -> Result<MemoryReading> {
        // A test daemon's tests decide what it admits, whatever the memory
        // of the machine running them.
        #[cfg(any(test, feature = "test-support"))]
        if self.operations.fakes() {
            return Ok(shoal_agents::capacity::ample_memory());
        }
        load::memory(levels, self.work_limit(), set_aside)
    }

    fn disk_swap_free(&self) -> u64 {
        #[cfg(any(test, feature = "test-support"))]
        if self.operations.fakes() {
            return 0;
        }
        load::disk_swap_free().unwrap_or(0)
    }

    fn pause_room(&self) -> u64 {
        #[cfg(any(test, feature = "test-support"))]
        if self.operations.fakes() {
            return 0;
        }
        load::pause_room().unwrap_or(0)
    }
}
