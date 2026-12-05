//! The records of a machine with no spaces.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::{hub::directory::KeptRemoved, space_names::SpaceName};
use shoal_store::Write;

use crate::daemon::SpaceRecords;

/// No space is recorded here, and nothing holds a number without one.
pub(super) struct NoSpaceRecords;

impl SpaceRecords for NoSpaceRecords {
    fn parent_id(&self, _: &Connection, _: &SpaceId) -> Result<Option<SpaceId>> {
        Ok(None)
    }

    fn parent_ids(&self, _: &Connection) -> Result<HashMap<SpaceId, SpaceId>> {
        Ok(HashMap::new())
    }

    fn below_elsewhere(&self, _: &Connection) -> Result<Vec<(SpaceId, SpaceId)>> {
        Ok(Vec::new())
    }

    fn first_absent_above(&self, _: &Connection, _: &SpaceId) -> Result<Option<SpaceId>> {
        Ok(None)
    }

    fn reserved_numbers(&self, _: &Connection) -> Result<Vec<SpaceNumber>> {
        Ok(Vec::new())
    }

    fn kept_removed(&self, _: &Connection) -> Result<KeptRemoved> {
        Ok(KeptRemoved::default())
    }

    fn space_ids(&self, _: &Connection) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn space_number(
        &self,
        _: &Connection,
        _: &SpaceId,
    ) -> Result<Option<(SpaceName, SpaceNumber)>> {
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
