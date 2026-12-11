//! The spaces' records in the service's store.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::{Read, State, Write};

use super::Recorded;
use crate::daemon::{SpaceRecords, SpaceStatus};

impl SpaceRecords for Recorded {
    fn selected_space(&self, db: &Read<'_>, selector: &SpaceSelector) -> Result<Option<SpaceId>> {
        let Some(id) = selector.given_id() else {
            return Ok(None);
        };
        let exists = shoal_store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [id])?;
        Ok(exists.then(|| id.to_owned()))
    }

    fn parent_ids(&self, state: &State) -> HashMap<SpaceId, SpaceId> {
        (shoal_store::parent_records::links(state))
            .map(|link| (link.space_id.clone(), link.parent_id.clone()))
            .collect()
    }

    fn ensure_takes_alerts(&self, db: &Read<'_>, id: &SpaceId) -> Result<()> {
        let present = shoal_store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [id])?;
        anyhow::ensure!(present, "no space {id}");
        Ok(())
    }

    /// A space is done once its record holds a completion.
    fn space_done(&self, _: &Read<'_>, id: &SpaceId) -> Result<bool> {
        let spaces = self.spaces.lock().unwrap();
        Ok((spaces.iter()).any(|space| space.id == *id && space.completion.is_some()))
    }

    fn record_space_mode(
        &self,
        _: &Write<'_>,
        _: &SpaceId,
        _: &ModeName,
        _: &PermissionsConfig,
    ) -> Result<()> {
        Ok(())
    }

    /// No chat converts into a workspace.
    fn converting_to_workspaces(&self, _: &Read<'_>) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    /// No move takes a space.
    fn moving_spaces(&self, _: &State) -> HashSet<SpaceId> {
        HashSet::new()
    }

    fn space_status(
        &self,
        read: &Read<'_>,
        id: &SpaceId,
        pushing: &dyn Fn(&str) -> bool,
    ) -> Result<Option<SpaceStatus>> {
        Absent.space_status(read, id, pushing)
    }
}
