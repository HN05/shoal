//! The processes spaces' commands left running, of which there are none.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::processes::Leftover;

use super::StandIn;
use crate::daemon::Leftovers;

impl Leftovers for StandIn {
    fn undelivered_leftovers(&self, _: &SpaceId, _: usize) -> Result<Vec<Leftover>> {
        Ok(Vec::new())
    }
}
