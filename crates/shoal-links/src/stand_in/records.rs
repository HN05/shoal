//! The records of other subsystems that the links' tests stand in for:
//! every space takes link changes.
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;
use std::collections::HashSet;

use crate::daemon::{
    AlertRecords, ApprovalRecords, BaseRecords, ConflictRecords, ReadyMarkRecords, Records,
    SpaceRecords, TreeRecords,
};

/// One stand-in per role of the records the tests reach, `Absent` unless
/// a test supplies it.
pub struct StandInRecords {
    pub ready_marks: Box<dyn ReadyMarkRecords>,
    pub bases: Box<dyn BaseRecords>,
    pub tree: Box<dyn TreeRecords>,
    pub alerts: Box<dyn AlertRecords>,
    /// The spaces whose work is done.
    pub done: HashSet<SpaceId>,
}

impl Default for StandInRecords {
    fn default() -> Self {
        Self {
            ready_marks: Box::new(Absent),
            bases: Box::new(Absent),
            tree: Box::new(Absent),
            alerts: Box::new(Absent),
            done: HashSet::new(),
        }
    }
}

impl Records for StandInRecords {
    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }

    fn ready_marks(&self) -> &dyn ReadyMarkRecords {
        &*self.ready_marks
    }

    fn bases(&self) -> &dyn BaseRecords {
        &*self.bases
    }

    fn conflicts(&self) -> &dyn ConflictRecords {
        &Absent
    }

    fn tree(&self) -> &dyn TreeRecords {
        &*self.tree
    }

    fn approvals(&self) -> &dyn ApprovalRecords {
        &Absent
    }

    fn alerts(&self) -> &dyn AlertRecords {
        &*self.alerts
    }
}

impl SpaceRecords for StandInRecords {
    fn ensure_accepts_links(&self, _: &Connection, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn accepts_links(&self, _: &Connection, _: &SpaceId) -> Result<bool> {
        Ok(true)
    }

    fn space_done(&self, _: &State, id: &SpaceId) -> bool {
        self.done.contains(id)
    }
}
