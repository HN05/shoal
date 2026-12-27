//! What links read and write of other subsystems' records in their own
//! transactions: whether a space takes link changes, the ready marks it
//! holds, the bases workspaces build on, their conflict checks, the space
//! tree, approval requests and queued alerts.
use anyhow::Result;
use shoal_coordination::alerts::Up;
use shoal_daemon_base::alerts::Refused;
use shoal_daemon_base::notifications::{Alerted, Source};
use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_ids::{space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_links::daemon::{
    AlertRecords, ApprovalRecords, BaseMove, BaseRecords, ConflictRecords, ProposalKind,
    ReadyMarkRecords, Records, SpaceRecords, TreeRecords,
};
use shoal_protocol::model::{ChangedOnBothSides, SpaceRef};
use shoal_store::tree::{Receiver, TrackedAgents};
use shoal_store::{Read, State, Write};

use crate::daemon::{
    agent_service::AgentRecords,
    alerts::NewAlert,
    approvals::{self, ApprovalRequest, proposals},
    coordination_service::CoordinationRecords,
    events::{self, EventKind},
    item_numbers::ItemNumber,
    messages,
    tree::{self, OwnAgents},
    workspace,
};

/// The records of other subsystems that links read and write, with
/// coordination's records, through which Shoal's alerts go up the tree.
pub(crate) struct LinkRecords(pub(crate) CoordinationRecords);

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
    fn ensure_accepts_links(&self, db: &Read<'_>, id: &SpaceId) -> Result<()> {
        super::ensure_accepts_links(db, id)
    }

    fn accepts_links(&self, db: &Read<'_>, id: &SpaceId) -> Result<bool> {
        super::accepts_links(db, id)
    }

    fn space_done(&self, state: &State, id: &SpaceId) -> bool {
        shoal_spaces::spaces::done::is_done(state, id)
    }
}

impl ReadyMarkRecords for LinkRecords {
    fn forget_ready_marks(&self, db: &Write<'_>, id: &SpaceId, urls: &[String]) -> Result<()> {
        crate::daemon::ready_marks::forget(db, id, urls)
    }
}

impl BaseRecords for LinkRecords {
    fn change_base(&self, tx: &Write<'_>, id: &WorktreeId, moved: &BaseMove<'_>) -> Result<bool> {
        let restacked = workspace::stack::Restacked {
            new_base: moved.new_base,
            target: moved.target,
            merged_head: moved.merged_head,
        };
        workspace::stack::replace_base(tx, id, moved.from, &restacked, moved.cause)
    }
}

impl ConflictRecords for LinkRecords {
    fn changed_on_both_sides(&self, state: &State) -> Vec<(SpaceId, ChangedOnBothSides)> {
        crate::daemon::workspace::conflicts::recorded::listing_files(state)
    }
}

impl TreeRecords for LinkRecords {
    fn delegated(&self, db: &Read<'_>, id: &SpaceId, agents: &OwnAgents) -> Result<Vec<SpaceRef>> {
        tree::delegated(db, id, agents)
    }

    fn receiving_paths(
        &self,
        db: &Read<'_>,
        id: &SpaceId,
        agents: &OwnAgents,
    ) -> Result<Vec<Vec<SpaceId>>> {
        tree::receiving_paths(db, id, agents)
    }

    fn delegated_elsewhere(
        &self,
        db: &Read<'_>,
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
            ProposalKind::Label => proposals::propose_label(tx, request),
        }
    }

    fn save_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
        proposals::save(tx, request)
    }

    fn forget_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
        events::record_approval(tx, EventKind::ApprovalDecided, request)?;
        proposals::remove(tx, &request.key)
    }

    fn retire_approval(&self, tx: &Write<'_>, key: &str) -> Result<()> {
        approvals::retire(tx, key)
    }

    fn approval_by_number(
        &self,
        db: &Read<'_>,
        number: ItemNumber,
    ) -> Result<Option<ApprovalRequest>> {
        approvals::by_number(db, number)
    }

    fn known_approval(&self, db: &Read<'_>, number: ItemNumber) -> Result<ApprovalRequest> {
        approvals::known(db, number)
    }

    fn approval_by_key(&self, db: &Read<'_>, key: &str) -> Result<Option<ApprovalRequest>> {
        approvals::by_key(db, key)
    }

    fn approval_requests(
        &self,
        db: &Read<'_>,
        space: Option<&SpaceId>,
    ) -> Result<Vec<ApprovalRequest>> {
        approvals::list_of_space(db, space)
    }
}

impl AlertRecords for LinkRecords {
    fn queue_alert_in(&self, tx: &Write<'_>, id: &SpaceId, alert: &NewAlert) -> Result<()> {
        messages::queue_in(tx, &AgentRecords, id, alert).map(drop)
    }

    fn offer_alert_in(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        alert: &NewAlert,
    ) -> Result<Result<Alerted, Refused>> {
        let offered = messages::offer_in(tx, &AgentRecords, id, alert, false)?;
        Ok(offered.map(|queued| Alerted {
            wakes: match queued.new {
                true => Wake::Messages.into(),
                false => Wakes::default(),
            },
            user: false,
        }))
    }

    fn tell_coordinator_in(
        &self,
        tx: &Write<'_>,
        agents: &TrackedAgents,
        alert: &NewAlert,
        for_user: bool,
    ) -> Result<Alerted> {
        let up = Up {
            alert: alert.clone(),
            for_user,
            source: Source::Daemon,
        };
        let (_, alerted) = shoal_coordination::alerts::send_up_alerted(tx, &self.0, agents, up)?;
        Ok(alerted)
    }

    fn coordinator_of(
        &self,
        db: &Read<'_>,
        id: &SpaceId,
        agents: &TrackedAgents,
    ) -> Result<Receiver> {
        shoal_coordination::alerts::daemon_event_receiver(db, id, agents)
    }
}
