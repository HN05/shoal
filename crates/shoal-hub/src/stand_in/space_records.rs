use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::{hub::directory::KeptRemoved, space_names::SpaceName};
use shoal_store::{Read, State, Write, watches::Interest};

use crate::daemon::SpaceRecords;

pub(super) struct NoSpaceRecords;

impl SpaceRecords for NoSpaceRecords {
    fn parent_id(&self, _: &State, _: &SpaceId) -> Result<SpaceId> {
        anyhow::bail!("no space recorded")
    }

    fn below_elsewhere(&self, _: &Read<'_>) -> Result<Vec<(SpaceId, SpaceId)>> {
        Ok(Vec::new())
    }

    fn first_absent_above(&self, _: &Read<'_>, _: &SpaceId) -> Result<Option<SpaceId>> {
        Ok(None)
    }

    fn reserved_numbers(&self, _: &Read<'_>) -> Result<Vec<SpaceNumber>> {
        Ok(Vec::new())
    }

    fn kept_removed(&self, _: &Read<'_>) -> Result<KeptRemoved> {
        Ok(KeptRemoved::default())
    }

    fn hold_interests(&self) -> Vec<Interest> {
        Vec::new()
    }

    fn space_ids(&self, _: &State) -> HashSet<SpaceId> {
        HashSet::new()
    }

    fn space_number(&self, _: &Read<'_>, _: &SpaceId) -> Result<Option<(SpaceName, SpaceNumber)>> {
        Ok(None)
    }

    fn renumber_space(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        from: SpaceNumber,
        to: SpaceNumber,
    ) -> Result<()> {
        Absent.renumber_space(tx, id, from, to)
    }

    fn renumber_reserved(
        &self,
        tx: &Write<'_>,
        from: SpaceNumber,
        to: SpaceNumber,
    ) -> Result<bool> {
        Absent.renumber_reserved(tx, from, to)
    }
}
