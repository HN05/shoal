//! The records of space numbers, for the tests on a machine in no hub.
use anyhow::Result;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_store::Write;

use crate::daemon::NumberRecords;

/// A machine that numbers its spaces itself, from no hub's sequence.
pub(crate) struct Unnumbered;

impl NumberRecords for Unnumbered {
    fn next_space_number(&self, _: &Write<'_>, _: &SpaceId) -> Result<Option<SpaceNumber>> {
        Ok(Default::default())
    }
}
