//! The records of the daemon's other subsystems that the spaces read and write
//! in their own transactions.
use crate::daemon::config_state::ConfigState;
use crate::time::UnixTime;
use shoal_store::{Read, State, Write};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use shoal_agents::queue::blockers;
use shoal_agents::restarts::failures::Failures;
use shoal_core::execution::recovery::{Carried, SavedEntry};
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_forge_types::items::link::ItemKind;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::agent::Agent;
use shoal_protocol::agent_tiers::{AgentSettingsChange, SpaceAgentSettings};
use shoal_protocol::executions::TurnRetry;
use shoal_protocol::model::{LinkedItem, Relation, SpaceLinks};
use shoal_protocol::reviews::ReviewStatus;
use shoal_protocol::space_state::{HeldLeases, PendingStart};
use shoal_protocol::state::{BlockerKind, ExecutionState};
use shoal_protocol::transcripts::ReportedSession;
use shoal_protocol::transfer::PackedWatches;
use shoal_spaces::daemon::{
    AgentRecord, AgentSettingsRecords, AgentTurn, AlertRecords, DemoRecords, Dropped,
    ExecutionRecords, JobRecords, LeaseRecords, LinkRecords, NumberRecords, PoolRecords,
    QueueRecords, RepositoryRecords, ReviewRecords, SavedRecords, SavedWatchRecords, TurnRecords,
    WakeRecords,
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
    recovery: Recovery,
    restart_failures: Failures,
}

enum Recovery {
    Live(Arc<ConfigState>),
    Snapshot { readings: bool, now: UnixTime },
}

impl SpaceRecords {
    pub(crate) fn new(
        coordination: CoordinationRecords,
        config: Arc<ConfigState>,
        restart_failures: Failures,
    ) -> Self {
        Self {
            coordination,
            recovery: Recovery::Live(config),
            restart_failures,
        }
    }

    fn recovery(&self) -> (bool, UnixTime) {
        match &self.recovery {
            Recovery::Live(config) => (
                config.current().machine.overload.recovery.enabled,
                UnixTime::now(),
            ),
            Recovery::Snapshot { readings, now } => (*readings, *now),
        }
    }
}

impl shoal_spaces::daemon::Records for SpaceRecords {
    fn notices(&self) -> &dyn shoal_spaces::daemon::NoticeRecords {
        &self.coordination.notices
    }

    fn for_view(self: Arc<Self>) -> Arc<dyn shoal_spaces::daemon::Records> {
        let (readings, now) = self.recovery();
        Arc::new(Self {
            coordination: self.coordination.clone(),
            recovery: Recovery::Snapshot { readings, now },
            restart_failures: self.restart_failures.clone(),
        })
    }

    fn links(&self) -> &dyn LinkRecords {
        self
    }

    fn turns(&self) -> &dyn TurnRecords {
        self
    }

    fn wakes(&self) -> &dyn WakeRecords {
        self
    }

    fn saved_watches(&self) -> &dyn SavedWatchRecords {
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

    fn agent_settings(&self) -> &dyn AgentSettingsRecords {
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

    fn jobs(&self) -> &dyn JobRecords {
        self
    }

    fn numbers(&self) -> &dyn NumberRecords {
        self
    }

    fn pool(&self) -> &dyn PoolRecords {
        self
    }

    fn demos(&self) -> &dyn DemoRecords {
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
        let records = crate::daemon::links::records::LinkRecords(self.coordination.clone());
        shoal_links::pr::relate_assigned(&records, tx, id)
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

    fn awaits_pr_merges(&self, state: &State, id: &SpaceId) -> bool {
        !shoal_links::pr::watched_prs(state, id).is_empty()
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
    fn agent_record(&self, db: &State, id: &SpaceId) -> Result<AgentRecord> {
        let (readings, now) = self.recovery();
        Ok(AgentRecord {
            state: turn_state::current(db, id),
            sleep: idle_wakes::sleep::current(db, id),
            wake_at: wake_timers::due_at(db, id),
            asleep: crate::daemon::agent_queue::asleep::current(db, id, readings, now),
            restart: restarts::record::current(db, id)?,
            restarting: restarts::record::restarting(db, id)?,
            untracked: turn_state::untracked(db, id),
        })
    }

    fn agent_turns(&self, db: &State, among: &Among) -> Result<HashMap<SpaceId, AgentTurn>> {
        let mut turns: HashMap<SpaceId, AgentTurn> = HashMap::new();
        for (id, status) in turn_state::current_among(db, among) {
            turns.entry(id).or_default().turn = Some(status.state);
        }
        for id in restarts::record::restarting_among(db, among)? {
            turns.entry(id).or_default().restarting = true;
        }
        for id in turn_state::untracked_among(db, among) {
            turns.entry(id).or_default().untracked = true;
        }
        let (readings, now) = self.recovery();
        let asleep = crate::daemon::agent_queue::asleep::among(db, among, readings, now);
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

    fn turn_retry(&self, state: &State, id: &SpaceId) -> Option<TurnRetry> {
        turn_retry::get(state, id)
    }
}

impl SavedWatchRecords for SpaceRecords {
    fn suspend_watches(&self, tx: &Write<'_>, id: &SpaceId, now: UnixTime) {
        shoal_watches::suspend(tx, id, now);
    }

    fn keep_watches(&self, tx: &Write<'_>, id: &SpaceId, now: UnixTime) {
        shoal_watches::keep(tx, id, now);
    }

    fn reopen_watches(&self, tx: &Write<'_>, id: &SpaceId) {
        shoal_watches::reopen(tx, id);
    }

    fn restore_watches(&self, tx: &Write<'_>, id: &SpaceId) {
        shoal_watches::restore(tx, id);
    }

    fn pack_watches(
        &self,
        state: &State,
        id: &SpaceId,
        now: UnixTime,
    ) -> Result<Option<PackedWatches>> {
        shoal_watches::pack(state, id, now)
    }

    fn unpack_watches(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        watches: PackedWatches,
        now: UnixTime,
    ) -> Result<()> {
        shoal_watches::unpack(tx, id, watches, now)
    }

    fn watch_state(&self, state: &State, id: &SpaceId) -> serde_json::Value {
        shoal_watches::heard_so_far(state, id)
    }
}

impl ExecutionRecords for SpaceRecords {
    fn other_executions(
        &self,
        state: &State,
        space: Option<&SpaceId>,
        own: Option<&ExecutionId>,
    ) -> Vec<(SpaceId, ExecutionId)> {
        executions::other_executions(state, space, own)
    }

    fn running_agents(&self, db: &State, id: &SpaceId) -> Result<Vec<ExecutionId>> {
        executions::running_agents(db, id)
    }

    fn agent_states(
        &self,
        db: &State,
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
    fn queued_agent(&self, state: &State, id: &SpaceId) -> Option<Agent> {
        shoal_agents::queue::store::queued_agent(state, id)
    }

    fn launch_waits(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> shoal_daemon_base::blockers::LaunchWaits {
        blockers::editing::launch_waits(state, id)
    }

    fn retain_waits(
        &self,
        tx: &shoal_store::Write<'_>,
        id: &SpaceId,
        waits: shoal_daemon_base::blockers::LaunchWaits,
    ) -> anyhow::Result<()> {
        blockers::editing::retain_waits(tx, id, waits)
    }

    fn launch_waits_to_open(&self, state: &State, id: &SpaceId) -> bool {
        shoal_agents::queue::store::launch_waits_to_open(state, id)
    }

    fn pending_starts(&self, state: &State, among: &Among) -> HashMap<SpaceId, PendingStart> {
        shoal_agents::queue::store::pending_starts(state, among)
    }

    fn queued_launches(&self, state: &State, among: &Among) -> HashSet<SpaceId> {
        shoal_agents::queue::store::queued_launches(state, among)
    }

    fn launch_space(&self, state: &State, entry: &str) -> Option<SpaceId> {
        shoal_store::agent_queue::launch_space(state, entry)
    }

    fn space_waits(&self, state: &State) -> Vec<SpaceWait> {
        let mut waits = Vec::new();
        for blocker in blockers::waiting_on(state) {
            let on = match blocker.kind {
                BlockerKind::Space => WaitedFor::Space(SpaceId::from(blocker.target)),
                BlockerKind::Launch => WaitedFor::QueuedAgent(
                    shoal_store::agent_queue::launch_space(state, &blocker.target),
                ),
                _ => continue,
            };
            waits.push(SpaceWait {
                waiting: blocker.space,
                on,
            });
        }
        waits
    }
}

impl SavedRecords for SpaceRecords {
    fn of_space(&self, state: &State, id: &SpaceId) -> Vec<SavedEntry> {
        shoal_agents::saved_agents::rows::of_space(state, id)
    }

    fn of_spaces(&self, state: &State, among: &Among) -> HashMap<SpaceId, Vec<SavedEntry>> {
        shoal_agents::saved_agents::rows::of_spaces(state, among)
    }

    fn by_space(&self, state: &State) -> HashMap<SpaceId, Vec<SavedEntry>> {
        shoal_agents::saved_agents::rows::by_space(state)
    }

    fn continued(&self, state: &State, execution: &ExecutionId) -> Carried {
        shoal_agents::saved_agents::sessions::continued(state, execution)
    }

    fn running_sessions(&self, state: &State, id: &SpaceId) -> Vec<AgentSessionId> {
        shoal_agents::saved_agents::sessions::of_space(state, id)
    }

    fn cleared_sessions(&self, state: &State, id: &SpaceId) -> Vec<ReportedSession> {
        shoal_agents::saved_agents::cleared::of_space(state, id)
    }

    fn finish_agents(&self, tx: &Write<'_>, id: &SpaceId) -> Result<ForeignFollowUps> {
        let finished =
            shoal_agents::queue::cancelled_restores::finish_work(tx, id, &self.restart_failures)?;
        Ok(ForeignFollowUps::new(finished))
    }
}

impl DemoRecords for SpaceRecords {
    fn plan_stops(&self, tx: &Write<'_>, id: &SpaceId) -> Result<ForeignFollowUps> {
        Ok(ForeignFollowUps::new(shoal_demos::stops::plan(tx, id)?))
    }
}

impl AgentSettingsRecords for SpaceRecords {
    fn of_space(&self, state: &State, id: &SpaceId) -> SpaceAgentSettings {
        shoal_agents::agent_settings::get(state, id)
    }

    fn change(&self, tx: &Write<'_>, id: &SpaceId, change: &AgentSettingsChange) {
        shoal_agents::agent_settings::change(tx, id, change);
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

    fn cancel_pending_reviews_of(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        shoal_reviews::written::cancel_pending_of_target(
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
    fn leasing_workspaces(&self, state: &State, name: &str) -> Vec<SpaceId> {
        shoal_leases::resources::holding_workspaces(state, name)
    }

    fn interrupt_clean_requests(&self, tx: &Write<'_>) -> Result<()> {
        shoal_leases::sim::interrupt_clean_requests(tx)
    }

    fn held_leases(&self, state: &State, among: &Among) -> HashMap<SpaceId, HeldLeases> {
        shoal_leases::held::held_among(state, among)
    }

    fn release_ports_and_permits(&self, tx: &Write<'_>, id: &SpaceId) {
        shoal_leases::released::release_ports_and_permits(tx, id);
    }

    fn workspace_ports(
        &self,
        state: &shoal_store::State,
        id: &SpaceId,
    ) -> Vec<shoal_protocol::model::PortReservation> {
        shoal_leases::ports::records::ports(state, Some(id))
    }
}

impl JobRecords for SpaceRecords {
    fn forget_claim(&self, tx: &Write<'_>, id: &SpaceId) {
        shoal_runner::jobs::forget_claim_of(tx, id);
    }

    fn claimed_spaces(&self, state: &State) -> HashSet<SpaceId> {
        shoal_runner::jobs::claimed_spaces(state).cloned().collect()
    }
}

impl NumberRecords for SpaceRecords {
    fn next_space_number(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
        crate::daemon::hub_service::numbering::next(tx, id)
    }
}

impl PoolRecords for SpaceRecords {
    fn claimed_space_unsettled(&self, state: &State, id: &SpaceId) -> bool {
        shoal_hub::claimed_space_unsettled(state, id)
    }
}
