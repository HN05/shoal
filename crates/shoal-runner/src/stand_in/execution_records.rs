//! The executions a test records.
use anyhow::Result;
use rusqlite::Connection;

use super::Recorded;
use crate::daemon::{ExecutionRecords, RecordedExecutions};

impl ExecutionRecords for Recorded {
    fn recorded_executions(&self, _: &Connection) -> Result<RecordedExecutions> {
        Ok(self.executions.lock().unwrap().clone())
    }
}
