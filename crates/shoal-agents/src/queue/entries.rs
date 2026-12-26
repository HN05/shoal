//! Operations on one queue entry, from its admission to the agent that takes
//! its slot, or its failure.
use crate::follow_ups::FollowUps;
use shoal_ids::{firing_ids::FiringId, space_ids::SpaceId};
use shoal_protocol::agent_tiers::{AgentSettingsChange, SpaceAgentSettings};
use shoal_store::agent_queue::EntryState;
use shoal_store::{State, Write};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};

use super::{
    blockers,
    dispatch::Start,
    entry_waits::{self, Blockers},
    reservations::ImmediateStart,
    store::{
        Awaits, Launch, LaunchRequest, ensure_recordable, entry, insert_launch, queued_start,
        record,
    },
    worker::Replacement,
};
use crate::Agents;
use crate::daemon::Daemon;
use crate::model::EntryWait;
use crate::model::QueueAdmission;
use crate::model::QueueEntry;
use crate::model::QueueRequest;
use crate::model::QueuedPlan;
use crate::model::RunningBuild;
use crate::model::Workspace;
use crate::state::QueueKind;
use crate::state::QueueState;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::rank::QueueRank;
use shoal_protocol::runs::Estimate;
use shoal_protocol::{space_names::SpaceSelector, time::UnixTime};
use shoal_schedule::scheduler::Ranked;

/// The refusal of an agent's launch while disk protection holds the agent
/// queue, with what becomes of the agent.
pub(super) fn disk_refusal(kept: &str) -> String {
    format!(
        "disk protection on this machine blocks this launch until free disk space recovers. {kept} Run `shoal status` on this machine outside a space to see the current disk problem"
    )
}

pub(crate) fn queued_agent_workspaces(state: &State) -> HashSet<SpaceId> {
    super::store::spaces_of_kinds(state, &[QueueKind::Launch, QueueKind::Restore])
}

impl Agents {
    /// Admit `request` to a free slot or queue it, while its space has no
    /// agent of its own. The daemon starts an admitted launch unless its
    /// caller starts it.
    pub async fn queue_add(
        &self,
        daemon: &dyn Daemon,
        request: QueueRequest,
    ) -> Result<QueueAdmission> {
        (self.queue_add_awaiting(daemon, request, Awaits::FailedSetup, Vec::new())).await
    }

    /// [`Self::queue_add`] for a launch that `awaits` what it says in its
    /// space, in place of the stopped or asleep agent it replaces.
    pub async fn queue_add_awaiting(
        &self,
        daemon: &dyn Daemon,
        request: QueueRequest,
        awaits: Awaits,
        assignment_blockers: Vec<Vec<String>>,
    ) -> Result<QueueAdmission> {
        let planned = &request.start.launch;
        let (now, caller_starts, replace) = (planned.now, planned.here, planned.replace);
        ensure!(
            !now || request.blockers.is_empty(),
            "a launch that starts now cannot be blocked"
        );
        let space = daemon.spaces().space(&request.space).await?;
        let repository = space.repository_id().cloned();
        let priority = match &repository {
            Some(repository) => {
                daemon
                    .spaces()
                    .launch_priority(&request, repository)
                    .await?
            }
            None => None,
        };
        let elsewhere =
            (self.spaces_elsewhere(daemon, repository.as_ref(), &request.blockers)).await?;
        let id = QueueEntryId::generate();
        let state = if now {
            EntryState::Starting
        } else {
            EntryState::Queued
        };
        let start = Start {
            id: id.clone(),
            name: request.name.clone(),
            env: request.env.clone(),
        };
        let launch = Launch {
            id: id.clone(),
            repository,
            request: LaunchRequest {
                priority,
                elsewhere,
                assignment_blockers,
                ..request.into()
            },
            state,
            space: Some(space.id.clone()),
            scope: None,
            awaits,
        };
        let launch = Arc::new(launch);
        if replace {
            self.prepare_replacement(daemon, &space, &launch).await?;
        }
        let _gate = self.claim_admission().await?;
        self.take_worker(daemon, &space, &launch, replace).await?;
        let (now, follow_ups) = self.record_space_launch(launch, space.id).await?;
        self.follow_up(daemon, follow_ups).await;
        let admitted = now || self.admit_waiting(daemon, Some(&id)).await?;
        // Kept before the gate opens, so no pass starts it in the background
        // before its caller holds it.
        if caller_starts && !admitted {
            self.agent_queue.keep_for_attach(&id);
        }
        // Read the response before a detached worker can take the entry.
        let admission = self
            .admission_of(daemon, &id, admitted && caller_starts)
            .await?;
        if admitted && !caller_starts {
            self.start_launches(daemon, vec![start], None).await?;
        }
        Ok(admission)
    }

    async fn record_space_launch(
        &self,
        launch: Arc<Launch>,
        space: SpaceId,
    ) -> Result<(bool, FollowUps)> {
        let (records, removals) = (self.records.clone(), self.removals.clone());
        let mut launch =
            Arc::into_inner(launch).context("launch still shared after replacement")?;
        self.store
            .write(move |tx| {
                if launch.state == EntryState::Starting {
                    ImmediateStart::read(&tx.state(), &*records, &space).apply(&mut launch);
                }
                let follow_ups = insert_launch(tx, &*records, &*removals, &launch)?;
                Ok((launch.state == EntryState::Starting, follow_ups))
            })
            .await
    }

    /// Stop the wrappers that wait to restore the asleep agent of `space`
    /// that `launch` replaces, once recording the launch would not refuse
    /// it, before the queue gate is taken. A waiting wrapper would refuse
    /// the replacement's own check, so that check follows the stop: when it
    /// refuses, such as for a launch queued meanwhile, the agent stays
    /// stopped for `shoal resume`.
    async fn prepare_replacement(
        &self,
        daemon: &dyn Daemon,
        space: &crate::model::Space,
        launch: &Arc<Launch>,
    ) -> Result<()> {
        self.ensure_launch_recordable(launch).await?;
        self.stop_asleep_wrappers(daemon, space).await
    }

    /// Give `launch` the one agent of `space`: refuse it while the space has
    /// an agent of its own, unless it `replaces` a stopped or asleep one,
    /// which goes once nothing refuses the launch. Requires the queue gate,
    /// which keeps another launch out until this one is recorded.
    async fn take_worker(
        &self,
        daemon: &dyn Daemon,
        space: &crate::model::Space,
        launch: &Arc<Launch>,
        replaces: bool,
    ) -> Result<()> {
        if !replaces {
            return self.ensure_takes_worker(space).await;
        }
        let replacement = self.check_replacement(space, launch).await?;
        self.replace_stopped_worker(daemon, replacement, None).await
    }

    /// Plan the replacement of the stopped or asleep agent of `space` by
    /// `launch`, refusing it wherever recording the launch or replacing the
    /// agent would.
    async fn check_replacement(
        &self,
        space: &crate::model::Space,
        launch: &Arc<Launch>,
    ) -> Result<Replacement> {
        self.ensure_launch_recordable(launch).await?;
        self.plan_replacement(space).await
    }

    /// Refuse `launch` where recording it would refuse it.
    async fn ensure_launch_recordable(&self, launch: &Arc<Launch>) -> Result<()> {
        let (launch, removals) = (launch.clone(), self.removals.clone());
        (self.store)
            .read(move |tx| ensure_recordable(tx, &*removals, &launch))
            .await
            .map(drop)
    }

    /// The answer to the launch `id`, which the caller starts when `start`:
    /// its entry and the entries waiting.
    pub async fn admission_of(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
        start: bool,
    ) -> Result<QueueAdmission> {
        let entries = self.queue_entries(daemon).await?;
        Ok(QueueAdmission {
            start,
            waiting: entries.iter().filter(|entry| entry.holds_a_place()).count(),
            entry: entries.into_iter().find(|entry| entry.id == *id),
        })
    }

    fn listed_space_blockers(&self, state: &State, entry: &QueueEntry) -> Option<Vec<String>> {
        let space = entry.space_id.as_ref()?;
        if entry.kind != QueueKind::Restore && entry.state != QueueState::Failed {
            return None;
        }
        let progress = self.records.spaces().progress(state, space);
        let mut targets: Vec<_> = progress
            .iter()
            .filter(|progress| progress.blocked())
            .flat_map(|progress| progress.all_blockers())
            .map(|(_, blocker)| blocker.target.clone())
            .collect();
        if entry.state == QueueState::Failed {
            for (_, target) in blockers::editing::launch_waits(state, space).targets {
                if !targets.contains(&target) {
                    targets.push(target);
                }
            }
        }
        (!targets.is_empty()).then_some(targets)
    }

    /// The spaces the launches of new chats go below, by entry, until they
    /// record their chat: the space that queued the launch, in whose scope
    /// it records the chat; none for a launch the user queued, which
    /// records it where the user's start names.
    pub fn launch_parents(&self, entries: &[QueueEntry]) -> HashMap<QueueEntryId, SpaceId> {
        (entries.iter())
            .filter(|entry| entry.kind == QueueKind::Launch && entry.space().is_none())
            .filter_map(|entry| Some((entry.id.clone(), entry.queued_by.clone()?)))
            .collect()
    }

    /// Entries, the starting ones first and then the waiting ones in rank
    /// order, with their rank, what blocks them and what each waiting one
    /// waits for, numbered once that is known.
    pub async fn queue_entries(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        let mut entries = self.ranked_entries(daemon).await?;
        let mut readiness = self.blocker_readiness(daemon).await?;
        let waking = self.restores_waiting_for_updates().await?;
        for entry in &mut entries {
            let own = match readiness.remove(&entry.id) {
                Some(blockers::Readiness::Waiting(blocked_by)) => Some(blocked_by),
                _ => None,
            };
            let space = self.listed_space_blockers(&self.store.state(), entry);
            let blockers = Blockers::of(own.as_deref().unwrap_or_default(), space.as_deref());
            if let Some(own) = own {
                entry.blockers = own;
            }
            if let Some(space) = space {
                entry.blockers = space;
            }
            if entry.state == QueueState::Queued {
                let waits_for_update = waking.contains(&entry.id);
                entry.wait = Some(self.listed_wait(entry, blockers, waits_for_update));
                entry.setup_hold = self.listed_setup_hold(daemon, entry).await;
                if let Some(estimate) = job_estimate(daemon, entry).await? {
                    entry.estimate = Some(estimate);
                }
            }
        }
        number_waiting(&mut entries);
        Ok(entries)
    }

    /// The entries of CI jobs as they are recorded, without what only
    /// ranking the queue tells: their rank, position, wait and estimate.
    pub fn job_entries(&self) -> Result<Vec<QueueEntry>> {
        let state = self.store.state();
        (record::jobs(&state).into_iter()).map(entry).collect()
    }

    /// The waiting launch or restore of the agent of the space `id`, as
    /// the queue lists it.
    pub async fn agent_queue_entry(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<QueueEntry>> {
        let entries = self.queue_entries(daemon).await?;
        Ok((entries.into_iter()).find(|entry| {
            entry.space() == Some(id)
                && entry.state == QueueState::Queued
                && matches!(entry.kind, QueueKind::Launch | QueueKind::Restore)
        }))
    }

    /// What the waiting `entry`, whose `blockers` are read, waits for: an
    /// entry no pass saw yet waits for an update where it `waits_for_update`.
    fn listed_wait(
        &self,
        entry: &QueueEntry,
        blockers: Blockers,
        waits_for_update: bool,
    ) -> EntryWait {
        let seen = self.agent_queue.entry_wait(&entry.id);
        entry_waits::listed_wait(blockers, seen, waits_for_update)
    }

    /// Entries, the starting ones first and then the waiting ones in rank
    /// order, each waiting one with its rank, then the failed launches. One
    /// that arrived since the rank was read goes last among those waiting.
    async fn ranked_entries(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        let ranked = self.ranked_queue(daemon).await?;
        let oneshots = self.agent_queue.waiting_oneshots();
        let state = self.store.state();
        let failed = super::failures::entries(&state)?;
        let mut entries = all_entries(&state)?;
        entries.extend(measured::waiting(&state, oneshots));
        let mut entries = in_rank_order(entries, ranked);
        entries.extend(failed);
        Ok(entries)
    }

    /// The commands, seed builds and CI jobs this machine runs, with what
    /// admission reserves for each.
    pub async fn running_builds(&self, daemon: &dyn Daemon) -> Result<Vec<RunningBuild>> {
        let oneshots = self.agent_queue.running_oneshots();
        let mut running = measured::running(&self.store.state(), oneshots);
        running.extend(self.running_job_builds(daemon).await?);
        Ok(running)
    }

    pub async fn queued_plan(&self, id: &QueueEntryId) -> Result<QueuedPlan> {
        let id = id.to_owned();
        let state = self.store.state();
        let found = record::entry(&state, &id).context("queue entry no longer exists")?;
        ensure!(
            found.kind() == QueueKind::Launch,
            "queue entry is no launch; it has no launch plan"
        );
        let start = queued_start(found.queued)?;
        let entry = entry(found)?;
        ensure!(
            entry.state == QueueState::Starting,
            "queue entry {} is still waiting for a heavy slot",
            entry.name
        );
        Ok(QueuedPlan { entry, start })
    }

    /// Hold the queue gate for an agent taking over `entry`'s slot. Refuses an
    /// entry no longer starting, whose start a stop or completion cancelled.
    /// The gate's claim keeps cancellation out until the agent has taken the slot.
    pub async fn reserve_queue_entry(
        &self,
        entry: &QueueEntryId,
    ) -> Result<shoal_daemon_base::claims::Claim> {
        let gate = self.claim_admission().await?;
        if self.agent_queue.holds_admission() {
            let reason = if self.agent_queue.disk_emergency() {
                disk_refusal("The agent remains queued.")
            } else {
                "the system is shutting down or sleeping, or its user is away or paused it; the agent queue starts this agent later".into()
            };
            self.return_start(entry).await?;
            bail!(reason);
        }
        if self.restore_sleeping(entry) {
            self.return_start(entry).await?;
            bail!(
                "manual sleep began before this restore started. The restore waits in the queue again"
            );
        }
        if !self.recovery_admission_holds(entry) {
            self.return_start(entry).await?;
            bail!(
                "the healthy readings that admitted this restore no longer hold; it waits in the agent queue again"
            );
        }
        ensure!(
            self.queue_entry_starting(entry).await?,
            "this agent's start from the agent queue was cancelled"
        );
        Ok(gate)
    }

    fn restore_sleeping(&self, id: &QueueEntryId) -> bool {
        let state = self.store.state();
        record::entry(&state, id).is_some_and(|entry| {
            entry.kind() == QueueKind::Restore
                && entry
                    .space()
                    .is_some_and(|space| crate::idle_wakes::sleep::manual(&state, space))
        })
    }

    /// Whether the healthy readings that admitted the restore `entry`, if
    /// they did, still hold: no stop, reload or unsafe reading advanced the
    /// recovery epoch since.
    fn recovery_admission_holds(&self, entry: &QueueEntryId) -> bool {
        (self.agent_queue.take_recovery_start(entry))
            .is_none_or(|epoch| epoch == self.overload_recovery.epoch())
    }

    /// Return the starting entry `id` to the queue, to be admitted again.
    async fn return_start(&self, id: &QueueEntryId) -> Result<()> {
        let id = id.to_owned();
        (self.store)
            .write(move |db| super::store::requeue_start(db, &id))
            .await
    }

    /// Count an open hold on an entry: a starting one keeps its slot, and a
    /// waiting one stays out of admission, since its holder starts it.
    pub async fn hold_queue_entry(&self, id: &QueueEntryId) -> Result<()> {
        ensure!(
            self.queue_entry_present(id).await?,
            "queue entry is no longer in the agent queue"
        );
        self.agent_queue.hold(id);
        Ok(())
    }

    /// Drop a hold; the entry's grace period starts once none remain.
    pub async fn release_queue_hold(&self, id: &QueueEntryId) -> Result<()> {
        self.agent_queue.release(id);
        let (id, now) = (id.to_owned(), UnixTime::now());
        self.store
            .write(move |db| {
                super::store::record::update(db, &id, |record| record.seen_at = Some(now))?;
                Ok(())
            })
            .await
    }

    /// Whether the entry `id` still waits or starts.
    pub async fn queue_entry_present(&self, id: &QueueEntryId) -> Result<bool> {
        let id = id.to_owned();
        Ok(shoal_store::agent_queue::get(&self.store.state(), &id).is_some())
    }

    pub async fn queue_entry_starting(&self, id: &QueueEntryId) -> Result<bool> {
        let id = id.to_owned();
        let state = self.store.state();
        let entry = shoal_store::agent_queue::get(&state, &id);
        Ok(entry.is_some_and(|entry| entry.state == EntryState::Starting))
    }

    /// Record the space `space` names as the one the launch `id` starts its
    /// agent in: a workspace as [`Self::attach_workspace`] does, a chat as
    /// [`Self::attach_chat`] does.
    pub async fn queue_attach(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
        space: &SpaceSelector,
    ) -> Result<()> {
        let space = daemon.spaces().space(space).await?;
        match space.into_workspace() {
            Ok(workspace) => {
                let follow_ups = self.attach_workspace(id, workspace).await?;
                self.follow_up(daemon, follow_ups).await;
                Ok(())
            }
            Err(chat) => self.attach_chat(daemon, id, &chat.id).await,
        }
    }

    /// Record `workspace` as the one the starting entry `id` started its
    /// agent in, which must be the one the launch names.
    async fn attach_workspace(&self, id: &QueueEntryId, workspace: Workspace) -> Result<FollowUps> {
        let id = id.to_owned();
        self.store
            .write(move |tx| {
                let started =
                    shoal_store::agent_queue::get(&tx.state(), &id).is_some_and(|entry| {
                        entry.state == EntryState::Starting
                            && entry.space_id.as_ref() == Some(&workspace.id)
                    });
                ensure!(
                    started,
                    "queue entry no longer starts, or starts its agent in another workspace"
                );
                blockers::replace_launch(tx, &id, &workspace.id);
                Ok(FollowUps::settle(&workspace.id))
            })
            .await
    }

    /// Whether an agent launch in the space, or one of a chat its scoped
    /// process queued that has not recorded the chat, waits in the queue or
    /// starts.
    pub async fn has_queued_launch(&self, space_id: &SpaceId) -> Result<bool> {
        let space_id = space_id.to_owned();
        Ok(super::store::has_queued_launch(
            &self.store.state(),
            &space_id,
        ))
    }

    /// The workspaces in which an agent launch or restore waits in the queue
    /// or starts.
    pub fn queued_agent_workspaces(&self) -> HashSet<SpaceId> {
        queued_agent_workspaces(&self.store.state())
    }

    /// End a starting entry that cannot start its agent and say why. A launch
    /// in a recorded space stays there as a failed entry, which `shoal resume`
    /// queues again. An entry that already ended, such as with its removed
    /// space, has no slot left to free.
    pub async fn fail_queue_entry(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
        error: &str,
    ) -> Result<()> {
        let (entry, text, alerting) = (id.to_owned(), error.to_owned(), self.alerting().await);
        let launch = record::get(&self.store.state(), id)
            .filter(|queued| queued.kind() == QueueKind::Launch)
            .map(|queued| queued.entry().agent.clone());
        let follow_ups = (self.store)
            .write(move |tx| super::failures::fail_start(tx, &alerting, &entry, &text))
            .await?;
        if let Some(agent) = launch {
            self.failed_profiles.launched(&agent, Some(UnixTime::now()));
        }
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// The agent a queued launch started takes over the slot its entry kept,
    /// as [`take_entry`] records it, and what made the launch.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn consume_queue_entry(
        &self,
        id: &QueueEntryId,
        workspace_id: &SpaceId,
    ) -> Option<LaunchSource> {
        let (entry, workspace) = (id.to_owned(), workspace_id.to_owned());
        let taken = (self.store)
            .write(move |tx| take_entry(tx, &entry, &workspace))
            .await;
        let taken = taken.unwrap_or_else(|error| {
            crate::log!("agent queue: {error:#}");
            None
        })?;
        self.took_queue_entry(taken)
    }

    /// The agent that took the entry of `taken` launched its profile; what
    /// made the launch.
    pub(crate) fn took_queue_entry(&self, taken: TakenEntry) -> Option<LaunchSource> {
        self.failed_profiles.launched(&taken.agent, None);
        taken.source
    }

    /// The issues queued launches without a space start on.
    pub async fn queued_issues(&self) -> Result<HashSet<ItemRef>> {
        Ok(super::store::queued_issues(&self.store.state()))
    }

    /// The issue and the PR each of the queue's launches starts on, by its
    /// entry.
    pub async fn queued_items(&self) -> Result<Vec<(QueueEntryId, super::store::PlannedItem)>> {
        Ok(super::store::queued_items(&self.store.state()))
    }

    /// The space the launch from `firing` was queued to start its agent
    /// in, whatever became of it since, while the queue keeps that.
    pub fn firing_launch(&self, firing: &FiringId) -> Option<SpaceId> {
        super::firings::space(&self.store.state(), firing, crate::time::UnixTime::now())
    }

    /// The workspace the launch `entry`, which left the queue, started its
    /// agent in, while it is recorded.
    pub async fn started_launch(&self, entry: &QueueEntryId) -> Result<Option<SpaceId>> {
        let state = self.store.state();
        Ok(super::started::workspace(
            &state,
            entry,
            crate::time::UnixTime::now(),
        ))
    }
}

/// Every entry of the queue, in arrival order.
fn all_entries(state: &State) -> Result<Vec<QueueEntry>> {
    (record::entries(state).into_iter()).map(entry).collect()
}

/// What the agent of the space `id` waits for in the queue, as `state`
/// records it, without the queue's ranking, which reads the config: the
/// first launch or restore that starts there, else its first failed
/// launch.
pub fn first_of_space(state: &State, id: &SpaceId) -> Result<Option<QueueEntry>> {
    if let Some(first) = record::of_space(state, id).into_iter().next() {
        return entry(first).map(Some);
    }
    let failed = super::failures::entries(state)?;
    Ok(failed.into_iter().find(|entry| entry.space() == Some(id)))
}

/// What the job of the job's entry `entry` is expected to use; none for
/// other entries and while it is unknown.
async fn job_estimate(daemon: &dyn Daemon, entry: &QueueEntry) -> Result<Option<Estimate>> {
    let (Some(job), Some(repository)) = (&entry.job, &entry.repository_id) else {
        return Ok(None);
    };
    let cost = daemon.job_admission().job_cost(repository, job).await?;
    Ok(cost.estimate)
}

/// `entries` with the starting ones first and then the waiting ones in the
/// order of `ranked`, each waiting one with its rank.
fn in_rank_order(mut entries: Vec<QueueEntry>, ranked: Vec<Ranked>) -> Vec<QueueEntry> {
    let mut ranked: HashMap<QueueEntryId, (usize, QueueRank)> = (ranked.into_iter())
        .enumerate()
        .map(|(place, ranked)| (ranked.id, (place, ranked.rank)))
        .collect();
    entries.sort_by_key(|entry| {
        let place = (ranked.get(&entry.id)).map_or(usize::MAX, |(place, _)| *place);
        (entry.state == QueueState::Queued, place)
    });
    let waiting = (entries.iter_mut()).filter(|entry| entry.state == QueueState::Queued);
    for entry in waiting {
        entry.rank = ranked.remove(&entry.id).map(|(_, rank)| rank);
    }
    entries
}

/// Number the `entries` that hold a place, in their order.
fn number_waiting(entries: &mut [QueueEntry]) {
    let placed = (entries.iter_mut()).filter(|entry| entry.holds_a_place());
    for (position, entry) in placed.enumerate() {
        entry.position = Some(position + 1);
    }
}

mod measured;
#[cfg(test)]
mod tests;

/// A queue entry an agent took over.
pub(crate) struct TakenEntry {
    /// What made the launch.
    source: Option<LaunchSource>,
    agent: shoal_protocol::agent::Agent,
}

/// The agent a queued launch started in `workspace` takes over the slot the
/// starting entry `id` kept, with the agent settings the launch gives the
/// space. Only that launch's agent names the entry, so another agent
/// registering in the same workspace leaves it starting. The workspace is
/// recorded as the one the launch started in as the entry goes, so a client
/// that no longer finds the entry finds the workspace.
pub(crate) fn take_entry(
    tx: &Write<'_>,
    id: &QueueEntryId,
    workspace: &SpaceId,
) -> Result<Option<TakenEntry>> {
    let state = tx.state();
    let Some(taken) = record::entry(&state, id).filter(|taken| {
        taken.core.state == EntryState::Starting && taken.space() == Some(workspace)
    }) else {
        return Ok(None);
    };
    let launch = taken.queued.launch();
    let source = launch.and_then(|launch| launch.source.clone());
    if let Some(given) = launch.map(|launch| launch.plan.agent_settings().clone()) {
        give_agent_settings(tx, workspace, given);
    }
    let agent = taken.queued.entry().agent.clone();
    super::store::remove_entries(tx, std::slice::from_ref(id))?;
    super::started::record(tx, id, workspace, crate::time::UnixTime::now());
    Ok(Some(TakenEntry {
        source: source.map(|source| source.source()),
        agent,
    }))
}

/// Give the space `id` the agent settings its start gave, once its agent
/// starts.
fn give_agent_settings(tx: &Write<'_>, id: &SpaceId, given: SpaceAgentSettings) {
    if !given.is_empty() {
        crate::agent_settings::change(tx, id, &AgentSettingsChange::Set(given));
    }
}
