//! The records of other subsystems that the links' tests stand in for:
//! every space takes link changes but a workspace whose recorded state
//! refuses them.
use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Read, State};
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
    fn ensure_accepts_links(&self, db: &Read<'_>, id: &SpaceId) -> Result<()> {
        anyhow::ensure!(
            self.accepts_links(db, id)?,
            "the workspace takes no link changes in its state"
        );
        Ok(())
    }

    fn accepts_links(&self, db: &Read<'_>, id: &SpaceId) -> Result<bool> {
        let state = shoal_store::spaces::workspace_state(db.state(), id);
        Ok(state.is_none_or(|state| state.accepts_links()))
    }

    fn space_done(&self, _: &State, id: &SpaceId) -> bool {
        self.done.contains(id)
    }
}

pub(super) struct WorkerRecords;

/// Takes any worker as a preparation's, since the spaces keep a
/// preparation's record.
impl shoal_daemon_base::operations::PreparationRecords for WorkerRecords {
    fn assign_preparation(
        &self,
        _: &shoal_store::Write<'_>,
        _: shoal_store::operations::OperationId,
        _: shoal_daemon_base::claims::ClaimId,
        _: &str,
    ) -> Result<()> {
        Ok(())
    }
}

impl shoal_daemon_base::operations::RevertRecords for WorkerRecords {
    fn assign_revert(
        &self,
        tx: &shoal_store::Write<'_>,
        id: shoal_store::operations::OperationId,
        claim: shoal_daemon_base::claims::ClaimId,
        worker: &str,
    ) -> Result<()> {
        crate::operations::assign_revert(tx, id, claim, worker)
    }
}

impl shoal_daemon_base::operations::PullOpeningRecords for WorkerRecords {
    fn assign_pull_opening(
        &self,
        tx: &shoal_store::Write<'_>,
        id: shoal_store::operations::OperationId,
        claim: shoal_daemon_base::claims::ClaimId,
        worker: &str,
    ) -> Result<()> {
        crate::operations::assign_pull_opening(tx, id, claim, worker)
    }
}
