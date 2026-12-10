//! The executions a test records.
use shoal_store::State;

use super::Recorded;
use crate::daemon::{ExecutionRecords, RecordedExecutions};

impl ExecutionRecords for Recorded {
    fn recorded_executions(&self, _: &State) -> RecordedExecutions {
        self.executions.lock().unwrap().clone()
    }
}
