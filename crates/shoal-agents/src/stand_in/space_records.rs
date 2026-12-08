//! The spaces' records in the service's store.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::{Read, Write};

use super::Recorded;
use crate::daemon::{SpaceRecords, SpaceStatus};

impl SpaceRecords for Recorded {
    fn selected_space(&self, db: &Connection, selector: &SpaceSelector) -> Result<Option<SpaceId>> {
        let Some(id) = selector.given_id() else {
            return Ok(None);
        };
        let exists = shoal_store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [id])?;
        Ok(exists.then(|| id.to_owned()))
    }

    fn parent_ids(&self, db: &Connection) -> Result<HashMap<SpaceId, SpaceId>> {
        Ok(db
            .prepare(&format!(
                "SELECT space_id, parent_id FROM {}",
                shoal_store::tree::parent_links()
            ))?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn ensure_takes_alerts(&self, db: &Connection, id: &SpaceId) -> Result<()> {
        let present = shoal_store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [id])?;
        anyhow::ensure!(present, "no space {id}");
        Ok(())
    }

    /// No space records a completion, as [`super::completions`] says.
    fn space_done(&self, _: &Connection, _: &SpaceId) -> Result<bool> {
        Ok(false)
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
    fn converting_to_workspaces(&self, _: &Connection) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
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
