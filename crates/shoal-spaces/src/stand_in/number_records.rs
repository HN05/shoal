use anyhow::Result;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_store::Write;

use crate::daemon::NumberRecords;

pub(crate) struct Unnumbered;

impl NumberRecords for Unnumbered {
    fn next_space_number(&self, _: &Write<'_>, _: &SpaceId) -> Result<Option<SpaceNumber>> {
        Ok(Default::default())
    }
}
