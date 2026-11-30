//! The records of spaces' links, for the tests whose spaces link nothing.
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{LinkedItem, Relation, SpaceLinks};

use crate::daemon::{Dropped, LinkRecords};

/// Spaces that link no issue, PR or CI run.
pub(crate) struct NothingLinked;

impl LinkRecords for NothingLinked {
    fn space_links(&self, _: &Connection, _: &SpaceId) -> Result<SpaceLinks> {
        Ok(Default::default())
    }

    fn assigned_items(
        &self,
        _: &Connection,
        _: &SpaceId,
        _: Option<shoal_forge_types::items::link::ItemKind>,
    ) -> Result<Vec<ItemRef>> {
        Ok(Default::default())
    }

    fn recorded_items(
        &self,
        db: &Connection,
        id: &SpaceId,
        relation: Relation,
    ) -> Result<Vec<LinkedItem>> {
        LinkRecords::recorded_items(&Absent, db, id, relation)
    }

    fn relate_assigned_prs(&self, _: &shoal_store::Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn remove_issue_links(
        &self,
        _: &Connection,
        _: &SpaceId,
    ) -> Result<(Vec<Dropped>, Vec<ItemRef>)> {
        Ok(Default::default())
    }
}
