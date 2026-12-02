//! The records of the daemon's other subsystems that the spaces read and write
//! in their own transactions.
use shoal_store::Write;
use std::path::PathBuf;

use anyhow::Result;
use rusqlite::Connection;
use shoal_core::execution::recovery::SavedFile;
use shoal_forge_types::items::link::ItemKind;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::TurnRetry;
use shoal_protocol::model::{LinkedItem, Relation, Repository, SpaceLinks};
use shoal_protocol::reviews::ReviewStatus;
use shoal_protocol::space_state::{HeldLeases, PendingStart};
use shoal_protocol::state::ExecutionState;
use shoal_spaces::daemon::{
    AgentRecord, AlertRecords, Dropped, ExecutionRecords, LeaseRecords, LinkRecords, NumberRecords,
    QueueRecords, RepositoryRecords, ReviewRecords, SavedRecords, TurnRecords, WakeRecords,
};
use std::collections::HashMap;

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

    fn coordination(&self) -> &dyn shoal_coordination::daemon::Records {
        &self.coordination
    }
}

impl LinkRecords for SpaceRecords {
    fn space_links(&self, db: &Connection, id: &SpaceId) -> Result<SpaceLinks> {
        Ok(shoal_links::linked::space_links(db, id)?)
    }

    fn assigned_items(
        &self,
        db: &Connection,
        id: &SpaceId,
        kind: Option<ItemKind>,
    ) -> Result<Vec<ItemRef>> {
        shoal_links::linked::assigned_items(db, id, kind)
    }

    fn recorded_items(
        &self,
        db: &Connection,
        id: &SpaceId,
        relation: Relation,
    ) -> Result<Vec<LinkedItem>> {
        Ok(shoal_links::linked::recorded_items(db, id, relation)?)
    }

    fn relate_assigned_prs(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        shoal_links::pr::relate_assigned(&crate::daemon::links::records::LinkRecords, tx, id)
    }

    fn awaits_merge_runs(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        shoal_links::wait::merge_lookups::awaits_merge_runs(db, id)
    }

    fn watches_prs(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        Ok(shoal_links::pr::registered(db, id)?)
    }

    fn remove_issue_links(
        &self,
        tx: &Connection,
        id: &SpaceId,
    ) -> Result<(Vec<Dropped>, Vec<ItemRef>)> {
        let assignees = (crate::daemon::links::issue::removed_assignees(tx, id)?.into_iter())
            .map(|dropped| Dropped {
                url: dropped.url,
                login: dropped.login,
            })
            .collect();
        Ok((
            assignees,
            crate::daemon::links::issue::removed_issues(tx, id)?,
        ))
    }
}

impl TurnRecords for SpaceRecords {
    /// With recovery's healthy readings on, an OOM-killed agent also waits
    /// for them.
    fn agent_record(&self, db: &Connection, id: &SpaceId) -> Result<AgentRecord> {
        Ok(AgentRecord {
            state: turn_state::current(db, id)?,
            sleep: idle_wakes::sleep::current(db, id)?,
            wake_at: wake_timers::due_at(db, id)?,
            asleep: crate::daemon::agent_queue::asleep::current(db, id, self.readings())?,
            restart: restarts::record::current(db, id)?,
            restarting: restarts::record::find(db, id)?.is_some_and(|recorded| recorded.begun),
            untracked: turn_state::untracked(db, id)?,
        })
    }
}

impl WakeRecords for SpaceRecords {
    fn cancel_wake(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        turn_retry::cancel(tx, id)?;
        wake_timers::cancel(tx, id)
    }

    fn turn_retry(&self, db: &Connection, id: &SpaceId) -> Result<Option<TurnRetry>> {
        turn_retry::get(db, id)
    }
}

impl ExecutionRecords for SpaceRecords {
    fn other_executions(
        &self,
        db: &Connection,
        space: Option<&SpaceId>,
        own: Option<&ExecutionId>,
    ) -> Result<Vec<(SpaceId, ExecutionId)>> {
        executions::other_executions(db, space, own)
    }

    fn running_agents(&self, db: &Connection, id: &SpaceId) -> Result<Vec<ExecutionId>> {
        executions::running_agents(db, id)
    }

    fn agent_states(&self, db: &Connection, id: &SpaceId) -> Result<Vec<ExecutionState>> {
        executions::agent_states(db, id)
    }

    fn forget_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        executions::forget_space(tx, id)
    }

    fn forget_command_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        executions::forget_commands(tx, id)
    }

    fn interrupt_executions(&self, tx: &Write<'_>) -> Result<()> {
        executions::lifecycle::interrupt_running(tx)
    }
}

impl QueueRecords for SpaceRecords {
    fn queued_agent(&self, db: &Connection, id: &SpaceId) -> Result<Option<Agent>> {
        shoal_agents::queue::store::queued_agent(db, id)
    }

    fn launch_waits_to_open(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        shoal_agents::queue::store::launch_waits_to_open(db, id)
    }

    fn pending_start(&self, db: &Connection, id: &SpaceId) -> Result<Option<PendingStart>> {
        shoal_agents::queue::store::pending_start(db, id)
    }

    fn has_queued_launch(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        shoal_agents::queue::store::has_queued_launch(db, id)
    }
}

impl SavedRecords for SpaceRecords {
    fn of_space(&self, db: &Connection, id: &SpaceId) -> Result<Vec<SavedFile>> {
        shoal_agents::saved_agents::rows::of_space(db, id)
    }

    fn by_space(&self, db: &Connection) -> Result<HashMap<SpaceId, Vec<SavedFile>>> {
        shoal_agents::saved_agents::rows::by_space(db)
    }
}

impl AlertRecords for SpaceRecords {
    fn hand_alerts_to_user(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Option<i64>> {
        messages::hand_to_user(tx, id)
    }

    fn ensure_holders_fit(&self, tx: &Connection, paths: &[PathBuf]) -> Result<()> {
        messages::ensure_holders_fit(tx, paths)
    }
}

impl ReviewRecords for SpaceRecords {
    fn latest_review(&self, db: &Connection, id: &SpaceId) -> Result<Option<ReviewStatus>> {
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
    fn all(&self, db: &Connection) -> Result<Vec<Repository>> {
        shoal_repositories::records::all(db)
    }

    fn touch_repository(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        shoal_repositories::records::touch(tx, id)
    }
}

impl LeaseRecords for SpaceRecords {
    fn leasing_workspaces(&self, db: &Connection, name: &str) -> Result<Vec<SpaceId>> {
        shoal_leases::resources::holding_workspaces(db, name)
    }

    fn interrupt_clean_requests(&self, tx: &Write<'_>) -> Result<()> {
        shoal_leases::sim::interrupt_clean_requests(tx)
    }

    fn held_leases(&self, db: &Connection, id: &SpaceId) -> Result<HeldLeases> {
        shoal_leases::held::held(db, id)
    }
}

impl NumberRecords for SpaceRecords {
    fn next_space_number(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
        crate::daemon::hub_service::numbering::next(tx, id)
    }
}
