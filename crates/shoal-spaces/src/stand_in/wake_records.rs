use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::TurnRetry;
use shoal_store::{State, Write};

use crate::daemon::WakeRecords;

pub(crate) struct Unscheduled;

impl WakeRecords for Unscheduled {
    fn cancel_wake(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn turn_retry(&self, _: &State, _: &SpaceId) -> Option<TurnRetry> {
        None
    }
}
