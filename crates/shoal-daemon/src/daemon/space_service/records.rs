//! The records of the daemon's other subsystems that the spaces read and write
//! in their own transactions.
use shoal_store::{Read, State, Write};
use std::path::PathBuf;

use anyhow::Result;
use shoal_agents::queue::blockers;
use shoal_core::execution::recovery::{Carried, SavedEntry};
use shoal_forge_types::items::link::ItemKind;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::TurnRetry;
use shoal_protocol::model::{LinkedItem, Relation, SpaceLinks};
use shoal_protocol::reviews::ReviewStatus;
use shoal_protocol::space_state::{HeldLeases, PendingStart};
use shoal_protocol::state::{BlockerKind, ExecutionState};
use shoal_spaces::daemon::{
    AgentRecord, AgentTurn, AlertRecords, Dropped, ExecutionRecords, LeaseRecords, LinkRecords,
    NumberRecords, PoolRecords, QueueRecords, RepositoryRecords, ReviewRecords, SavedRecords,
    TurnRecords, WakeRecords,
};
use shoal_spaces::moves::{SpaceWait, WaitedFor};
use shoal_store::among::Among;
use std::collections::{HashMap, HashSet};

use crate::daemon::{
    coordination_service::CoordinationRecords, executions, idle_wakes, messages, restarts,
    turn_retry, turn_state, wake_timers,
};

/// The records of the daemon's other subsystems, as the spaces read and
/// write them in their own transactions.
pub(crate) struct SpaceRecords {
    pub(crate) coordination: CoordinationRecords,
    /// The config, whose recovery setting says what wakes an asleep agent.
    pub(crate) config: std::sync::Arc<crate::daemon::config_state::ConfigState>,
}

impl SpaceRecords {
    /// Whether recovery's healthy readings admit restores.
    fn readings(&self) -> bool {
        self.config.current().machine.overload.recovery.enabled
    }
}

impl shoal_spaces::daemon::Records for SpaceRecords {
    fn links(&self) -> &dyn LinkRecords {
        self
    }

    fn turns(&self) -> &dyn TurnRecords {
        self
    }

    fn wakes(&self) -> &dyn WakeRecords {
        self
    }

    fn executions(&self) -> &dyn ExecutionRecords {
        self
    }

    fn queue(&self) -> &dyn QueueRecords {
        self
    }

    fn saved(&self) -> &dyn SavedRecords {
        self
    }

    fn alerts(&self) -> &dyn AlertRecords {
        self
    }

    fn reviews(&self) -> &dyn ReviewRecords {
        self
    }

    fn repositories(&self) -> &dyn RepositoryRecords {
        self
    }

    fn leases(&self) -> &dyn LeaseRecords {
        self
    }

    fn numbers(&self) -> &dyn NumberRecords {
        self
    }

    fn pool(&self) -> &dyn PoolRecords {
        self
    }

    fn coordination(&self) -> &dyn shoal_coordination::daemon::Records {
        &self.coordination
    }
}

impl LinkRecords for SpaceRecords {
    fn space_links(&self, state: &State, id: &SpaceId) -> Result<SpaceLinks> {
        shoal_links::linked::space_links(state, id)
    }

    fn assigned_items(
        &self,
        state: &State,
        id: &SpaceId,
        kind: Option<ItemKind>,
    ) -> Result<Vec<ItemRef>> {
        shoal_links::linked::assigned_items(state, id, kind)
    }

    fn recorded_items(
        &self,
        state: &State,
        id: &SpaceId,
        relation: Relation,
    ) -> Result<Vec<LinkedItem>> {
        shoal_links::linked::recorded_items(state, id, relation)
    }

    fn relate_assigned_prs(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        shoal_links::pr::relate_assigned(&crate::daemon::links::records::LinkRecords, tx, id)
    }

    fn with_assigned_issues(&self, state: &State, among: &Among) -> Result<HashSet<SpaceId>> {
        Ok(shoal_links::linked::with_assigned_issues(state, among))
    }

    fn awaiting_merge_runs(&self, state: &State, among: &Among) -> Result<HashSet<SpaceId>> {
        Ok(shoal_links::wait::merge_lookups::awaiting_merge_runs(
            state, among,
        ))
    }

    fn watching_prs(&self, state: &State, among: &Among) -> Result<HashSet<SpaceId>> {
        Ok(shoal_links::pr::registered_among(state, among))
    }

    fn remove_issue_links(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Result<(Vec<Dropped>, Vec<ItemRef>)> {
        let removed = crate::daemon::links::issue::removed_assignees(state, id)?;
        let assignees = (removed.into_iter())
            .map(|dropped| Dropped {
                url: dropped.url,
                login: dropped.login,
            })
            .collect();
        Ok((
            assignees,
            crate::daemon::links::issue::removed_issues(state, id)?,
        ))
    }
}

impl TurnRecords for SpaceRecords {
    /// With recovery's healthy readings on, an OOM-killed agent also waits
    /// for them.
    fn agent_record(&self, db: &Read<'_>, id: &SpaceId) -> Result<AgentRecord> {
        Ok(AgentRecord {
            state: turn_state::current(db, id)?,
            sleep: idle_wakes::sleep::current(db.state(), id),
            wake_at: wake_timers::due_at(db.state(), id),
            asleep: crate::daemon::agent_queue::asleep::current(db, id, self.readings())?,
            restart: restarts::record::current(db.state(), id)?,
            restarting: restarts::record::restarting(db.state(), id)?,
            untracked: turn_state::untracked(db.state(), id),
        })
    }

    fn agent_turns(&self, db: &Read<'_>, among: &Among) -> Result<HashMap<SpaceId, AgentTurn>> {
        let mut turns: HashMap<SpaceId, AgentTurn> = HashMap::new();
        for (id, status) in turn_state::current_among(db, among)? {
            turns.entry(id).or_default().turn = Some(status.state);
        }
        for id in restarts::record::restarting_among(db.state(), among)? {
            turns.entry(id).or_default().restarting = true;
        }
        for id in turn_state::untracked_among(db.state(), among) {
            turns.entry(id).or_default().untracked = true;
        }
        let asleep = crate::daemon::agent_queue::asleep::among(db, among, self.readings())?;
        for (id, asleep) in asleep {
            turns.entry(id).or_default().asleep = Some(asleep);
        }
        Ok(turns)
    }
}

impl WakeRecords for SpaceRecords {
    fn cancel_wake(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        turn_retry::cancel(tx, id);
        wake_timers::cancel(tx, id);
        Ok(())
    }

    fn turn_retry(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<TurnRetry>> {
        Ok(turn_retry::get(db.state(), id))
    }
}

impl ExecutionRecords for SpaceRecords {
    fn other_executions(
        &self,
        db: &Read<'_>,
        space: Option<&SpaceId>,
        own: Option<&ExecutionId>,
    ) -> Result<Vec<(SpaceId, ExecutionId)>> {
        executions::other_executions(db, space, own)
    }

    fn running_agents(&self, db: &Read<'_>, id: &SpaceId) -> Result<Vec<ExecutionId>> {
        executions::running_agents(db, id)
    }

    fn agent_states(
        &self,
        db: &Read<'_>,
        among: &Among,
    ) -> Result<HashMap<SpaceId, Vec<ExecutionState>>> {
        executions::agent_states(db, among)
    }

    fn forget_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        executions::forget_space(tx, id)
    }

    fn forget_command_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        executions::forget_commands(tx, id)
    }

    fn interrupt_executions(&self, tx: &Write<'_>) -> Result<()> {
        executions::lifecycle::interrupt_connected(tx)
    }
}

impl QueueRecords for SpaceRecords {
    fn queued_agent(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<Agent>> {
        shoal_agents::queue::store::queued_agent(db, id)
    }

    fn launch_waits_to_open(&self, db: &Read<'_>, id: &SpaceId) -> Result<bool> {
        shoal_agents::queue::store::launch_waits_to_open(db, id)
    }

    fn pending_starts(
        &self,
        db: &Read<'_>,
        among: &Among,
    ) -> Result<HashMap<SpaceId, PendingStart>> {
        shoal_agents::queue::store::pending_starts(db, among)
    }

    fn queued_launches(&self, db: &Read<'_>, among: &Among) -> Result<HashSet<SpaceId>> {
        shoal_agents::queue::store::queued_launches(db, among)
    }

    fn space_waits(&self, db: &Read<'_>) -> Result<Vec<SpaceWait>> {
        let mut waits = Vec::new();
        for blocker in blockers::waiting_on(db)? {
            let on = match blocker.kind {
                BlockerKind::Space => WaitedFor::Space(SpaceId::from(blocker.target)),
                BlockerKind::Launch => {
                    WaitedFor::QueuedAgent(blockers::launch_space(db, &blocker.target)?)
                }
                _ => continue,
            };
            waits.push(SpaceWait {
                waiting: blocker.space,
                on,
            });
        }
        Ok(waits)
    }
}

impl SavedRecords for SpaceRecords {
    fn of_space(&self, db: &Read<'_>, id: &SpaceId) -> Result<Vec<SavedEntry>> {
        shoal_agents::saved_agents::rows::of_space(db, id)
    }

    fn of_spaces(&self, db: &Read<'_>, among: &Among) -> Result<HashMap<SpaceId, Vec<SavedEntry>>> {
        shoal_agents::saved_agents::rows::of_spaces(db, among)
    }

    fn by_space(&self, db: &Read<'_>) -> Result<HashMap<SpaceId, Vec<SavedEntry>>> {
        shoal_agents::saved_agents::rows::by_space(db)
    }

    fn continued(&self, db: &Read<'_>, execution: &ExecutionId) -> Result<Carried> {
        shoal_agents::saved_agents::sessions::continued(db, execution)
    }

    fn running_sessions(&self, db: &Read<'_>, id: &SpaceId) -> Result<Vec<AgentSessionId>> {
        shoal_agents::saved_agents::sessions::of_space(db, id)
    }
}

impl AlertRecords for SpaceRecords {
    fn hand_alerts_to_user(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Option<i64>> {
        messages::hand_to_user(tx, id)
    }

    fn ensure_holders_fit(&self, db: &Read<'_>, paths: &[PathBuf]) -> Result<()> {
        messages::ensure_holders_fit(db, paths)
    }
}

impl ReviewRecords for SpaceRecords {
    fn latest_review(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<ReviewStatus>> {
        shoal_reviews::store::latest_status(db, &crate::daemon::review_service::ReviewRecords, id)
    }

    fn drop_pending_reviews(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        shoal_reviews::written::drop_pending_of_removed(
            tx,
            &crate::daemon::review_service::ReviewRecords,
            id,
        )
    }
}

impl RepositoryRecords for SpaceRecords {
    fn touch_repository(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        shoal_repositories::records::touch(tx, id)
    }

    fn move_destinations(&self, state: &State) -> Result<Vec<PathBuf>> {
        shoal_repositories::moves::destinations(state)
    }
}

impl LeaseRecords for SpaceRecords {
    fn leasing_workspaces(&self, db: &Read<'_>, name: &str) -> Result<Vec<SpaceId>> {
        Ok(shoal_leases::resources::holding_workspaces(
            db.state(),
            name,
        ))
    }

    fn interrupt_clean_requests(&self, tx: &Write<'_>) -> Result<()> {
        shoal_leases::sim::interrupt_clean_requests(tx)
    }

    fn held_leases(&self, db: &Read<'_>, among: &Among) -> Result<HashMap<SpaceId, HeldLeases>> {
        Ok(shoal_leases::held::held_among(db.state(), among))
    }

    fn workspace_ports(
        &self,
        state: &shoal_store::State,
        id: &SpaceId,
    ) -> Vec<shoal_protocol::model::PortReservation> {
        shoal_leases::ports::records::ports(state, Some(id))
    }
}

impl NumberRecords for SpaceRecords {
    fn next_space_number(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
        crate::daemon::hub_service::numbering::next(tx, id)
    }
}

impl PoolRecords for SpaceRecords {
    fn claimed_space_unsettled(&self, db: &Read<'_>, id: &SpaceId) -> Result<bool> {
        Ok(shoal_hub::claimed_space_unsettled(db.state(), id))
    }
}
