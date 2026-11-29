//! What links read and write of other subsystems' records in their own
//! transactions: whether a space takes link changes, the ready marks it
//! holds, the bases workspaces build on, their conflict checks, the space
//! tree, approval requests and queued alerts.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_links::daemon::{
    AlertRecords, ApprovalRecords, BaseRecords, ConflictRecords, ProposalKind, ReadyMarkRecords,
    Records, SpaceRecords, TreeRecords,
};
use shoal_protocol::model::{ChangedOnBothSides, SpaceRef};
use shoal_store::Write;

use crate::daemon::{
    agent_service::AgentRecords,
    alerts::NewAlert,
    approvals::{self, ApprovalRequest, proposals},
    events::{self, EventKind},
    item_numbers::ItemNumber,
    messages,
    tree::{self, OwnAgents},
    workspace::record_base_changed,
};
use crate::model::EventCause;

/// The records of other subsystems that links read and write.
pub(crate) struct LinkRecords;

impl Records for LinkRecords {
    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }

    fn ready_marks(&self) -> &dyn ReadyMarkRecords {
        self
    }

    fn bases(&self) -> &dyn BaseRecords {
        self
    }

    fn conflicts(&self) -> &dyn ConflictRecords {
        self
    }

    fn tree(&self) -> &dyn TreeRecords {
        self
    }

    fn approvals(&self) -> &dyn ApprovalRecords {
        self
    }

    fn alerts(&self) -> &dyn AlertRecords {
        self
    }
}

impl SpaceRecords for LinkRecords {
    fn ensure_accepts_links(&self, db: &Connection, id: &SpaceId) -> Result<()> {
        super::ensure_accepts_links(db, id)
    }

    fn accepts_links(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        super::accepts_links(db, id)
    }
}

impl ReadyMarkRecords for LinkRecords {
    fn forget_ready_marks(&self, db: &Write<'_>, id: &SpaceId, urls: &[String]) -> Result<()> {
        crate::daemon::ready_marks::forget(db, id, urls)
    }
}

impl BaseRecords for LinkRecords {
    fn builds_on(&self, db: &Connection, base: &SpaceId, id: &SpaceId) -> Result<bool> {
        Ok(db.query_row(
            "WITH RECURSIVE up(id) AS (SELECT ?1
                UNION SELECT workspaces.base_workspace_id FROM workspaces JOIN up USING(id)
                    WHERE workspaces.base_workspace_id IS NOT NULL)
             SELECT EXISTS(SELECT 1 FROM up WHERE id=?2)",
            rusqlite::params![base, id],
            |row| row.get(0),
        )?)
    }

    fn change_base(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        base: &SpaceId,
        new_base: Option<&SpaceId>,
        cause: EventCause,
    ) -> Result<bool> {
        let changed = tx.execute(
            "UPDATE workspaces SET base_workspace_id=?3 WHERE id=?1 AND base_workspace_id=?2",
            rusqlite::params![id, base, new_base],
        )?;
        if changed > 0 {
            record_base_changed(tx, id, cause)?;
        }
        Ok(changed > 0)
    }
}

impl ConflictRecords for LinkRecords {
    fn changed_on_both_sides(&self, db: &Connection) -> Result<Vec<(SpaceId, ChangedOnBothSides)>> {
        crate::daemon::workspace::conflicts::recorded::listing_files(db)
    }
}

impl TreeRecords for LinkRecords {
    fn delegated(
        &self,
        db: &Connection,
        id: &SpaceId,
        agents: &OwnAgents,
    ) -> Result<Vec<SpaceRef>> {
        tree::delegated(db, id, agents)
    }

    fn receiving_paths(
        &self,
        db: &Connection,
        id: &SpaceId,
        agents: &OwnAgents,
    ) -> Result<Vec<Vec<SpaceId>>> {
        tree::receiving_paths(db, id, agents)
    }

    fn delegated_elsewhere(
        &self,
        db: &Connection,
        agents: &OwnAgents,
    ) -> Result<Vec<(SpaceId, Vec<SpaceRef>)>> {
        tree::delegated_elsewhere(db, agents)
    }
}

impl ApprovalRecords for LinkRecords {
    fn record_proposal(
        &self,
        tx: &Write<'_>,
        request: ApprovalRequest,
        kind: ProposalKind,
    ) -> Result<(ApprovalRequest, bool)> {
        match kind {
            ProposalKind::Issue => proposals::propose_issue(tx, request),
            ProposalKind::Pull => proposals::propose_pull(tx, request),
            ProposalKind::Push => proposals::propose_push(tx, request),
        }
    }

    fn save_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
        proposals::save(tx, request)
    }

    fn forget_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
        events::record_approval(tx, EventKind::ApprovalDecided, request)?;
        proposals::remove(tx, &request.key)
    }

    fn retire_approval(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
        approvals::retire(tx, request)
    }

    fn approval_by_number(
        &self,
        db: &Connection,
        number: ItemNumber,
    ) -> Result<Option<ApprovalRequest>> {
        approvals::by_number(db, number)
    }

    fn approval_by_key(&self, db: &Connection, key: &str) -> Result<Option<ApprovalRequest>> {
        approvals::by_key(db, key)
    }

    fn approval_requests(
        &self,
        db: &Connection,
        space: Option<&SpaceId>,
    ) -> Result<Vec<ApprovalRequest>> {
        approvals::list_of_space(db, space)
    }
}

impl AlertRecords for LinkRecords {
    fn queue_alert_in(&self, tx: &Write<'_>, id: &SpaceId, alert: &NewAlert) -> Result<()> {
        messages::queue_in(tx, &AgentRecords, id, alert).map(drop)
    }
}
