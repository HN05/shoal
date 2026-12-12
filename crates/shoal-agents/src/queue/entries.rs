//! Operations on one queue entry, from its admission to the agent that takes
//! its slot, or its failure.
use shoal_ids::{firing_ids::FiringId, space_ids::SpaceId};
use shoal_store::Read;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};

use super::{
    blockers,
    dispatch::Start,
    entry_waits::{self, Blockers},
    state::{MeasuredKind, OneShotWork, WaitingOneShot},
    store::{
        Awaits, ENTRY_COLUMNS, Launch, LaunchRequest, ensure_recordable, entry, insert_launch,
        queued_start,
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
use crate::model::Workspace;
use crate::state::QueueKind;
use crate::state::QueueState;
use shoal_daemon_base::alerts::AlertKind;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::rank::QueueRank;
use shoal_protocol::runs::Estimate;
use shoal_protocol::{
    space_names::{SpaceName, SpaceSelector},
    time::UnixTime,
};
use shoal_schedule::scheduler::Ranked;

impl Agents {
    /// Admit `request` to a free slot or queue it, while its space has no
    /// agent of its own. The daemon starts an admitted launch unless its
    /// caller starts it.
    pub async fn queue_add(
        &self,
        daemon: &dyn Daemon,
        request: QueueRequest,
    ) -> Result<QueueAdmission> {
        (self.queue_add_awaiting(daemon, request, Awaits::FailedSetup)).await
    }

    /// [`Self::queue_add`] for a launch that `awaits` what it says in its
    /// space, in place of the stopped or asleep agent it replaces.
    pub async fn queue_add_awaiting(
        &self,
        daemon: &dyn Daemon,
        request: QueueRequest,
        awaits: Awaits,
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
        let id = QueueEntryId::generate();
        let state = if now {
            QueueState::Starting
        } else {
            QueueState::Queued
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
                ..request.into()
            },
            state,
            space: Some(space.id.clone()),
            scope: None,
            awaits,
        };
        let launch = std::sync::Arc::new(launch);
        if replace {
            self.prepare_replacement(daemon, &space, &launch).await?;
        }
        let _gate = self.claim_admission().await?;
        self.take_worker(daemon, &space, &launch, replace).await?;
        let (records, removals) = (self.records.clone(), self.removals.clone());
        self.store
            .write(move |tx| insert_launch(tx, &*records, &*removals, &launch))
            .await?;
        // Its queued agent works the space's issues.
        daemon.links().settle_agent(&space.id);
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
            waiting: entries
                .iter()
                .filter(|entry| entry.state == QueueState::Queued)
                .count(),
            entry: entries.into_iter().find(|entry| entry.id == *id),
        })
    }

    /// What blocks the space of the restore `entry` of an agent Shoal
    /// stopped because its space was blocked, by name or URL; none for any
    /// other entry.
    async fn blocked_restore(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
    ) -> Result<Option<Vec<String>>> {
        let (Some(workspace), Some(execution)) = (&entry.space_id, &entry.execution) else {
            return Ok(None);
        };
        if !self.restore_waits_for_unblock(execution).await? {
            return Ok(None);
        }
        let progress = daemon
            .completions()
            .space_progress(&SpaceSelector::id(workspace))
            .await?;
        Ok(Some(
            (progress.iter())
                .flat_map(|progress| progress.all_blockers())
                .map(|(_, blocker)| blocker.name.clone())
                .collect(),
        ))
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
    /// order, numbered, with their rank, what blocks them and what each
    /// waiting one waits for.
    pub async fn queue_entries(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        let mut entries = self.ranked_entries(daemon).await?;
        let mut readiness = self.blocker_readiness(daemon).await?;
        let waking = self.restores_waiting_for_updates().await?;
        for entry in &mut entries {
            let own = match readiness.remove(&entry.id) {
                Some(blockers::Readiness::Waiting(blocked_by)) => Some(blocked_by),
                _ => None,
            };
            let space = self.blocked_restore(daemon, entry).await?;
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
                if let Some(estimate) = job_estimate(daemon, entry).await? {
                    entry.estimate = Some(estimate);
                }
            }
        }
        Ok(entries)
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
    /// order, each waiting one numbered and with its rank, then the failed
    /// launches. One that arrived since the rank was read goes last among
    /// those waiting.
    async fn ranked_entries(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        let ranked = self.ranked_queue(daemon).await?;
        let oneshots = self.agent_queue.waiting_oneshots();
        let (mut entries, failed, commands) = (self.store)
            .read(move |db| {
                let failed = super::failures::entries(db)?;
                Ok((all_entries(db)?, failed, waiting_commands(db, oneshots)?))
            })
            .await?;
        entries.extend(commands);
        let mut entries = in_rank_order(entries, ranked);
        entries.extend(failed);
        Ok(entries)
    }

    pub async fn queued_plan(&self, id: &QueueEntryId) -> Result<QueuedPlan> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                let (entry, start) = db
                    .query_row(
                        &format!("SELECT {ENTRY_COLUMNS} FROM agent_queue WHERE id=?1"),
                        [&id],
                        |row| {
                            let entry = entry(row)?;
                            let launch = entry.kind == QueueKind::Launch;
                            let start = launch.then(|| queued_start(row)).transpose()?;
                            Ok((entry, start))
                        },
                    )
                    .optional()?
                    .context("queue entry no longer exists")?;
                let start = start.context("queue entry is no launch; it has no launch plan")?;
                ensure!(
                    entry.state == QueueState::Starting,
                    "queue entry {} is still waiting for a heavy slot",
                    entry.name
                );
                Ok(QueuedPlan { entry, start })
            })
            .await
    }

    /// Hold the queue gate for an agent taking over `entry`'s slot. Refuses an
    /// entry no longer starting, whose start a stop or completion cancelled.
    /// Returns one to the queue while the system shuts down or the machine
    /// sleeps, or once a stop, reload or unsafe reading withdrew the healthy
    /// readings that admitted it. The gate's claim keeps cancellation out until the
    /// agent has taken the slot.
    pub async fn reserve_queue_entry(
        &self,
        entry: &QueueEntryId,
    ) -> Result<shoal_daemon_base::claims::Claim> {
        let gate = self.claim_admission().await?;
        if self.agent_queue.holds_admission() {
            self.return_start(entry).await?;
            bail!(
                "the system is shutting down or sleeping, or its user is away or paused it; the agent queue starts this agent later"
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
        self.store
            .read(move |db| shoal_store::exists(db, "SELECT 1 FROM agent_queue WHERE id=?1", [id]))
            .await
    }

    pub async fn queue_entry_starting(&self, id: &QueueEntryId) -> Result<bool> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                shoal_store::exists(
                    db,
                    "SELECT 1 FROM agent_queue WHERE id=?1 AND state=?2",
                    params![id, QueueState::Starting],
                )
            })
            .await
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
        let space_id = space.id.clone();
        match space.into_workspace() {
            Ok(workspace) => self.attach_workspace(id, workspace).await,
            Err(chat) => self.attach_chat(id, &chat.id).await,
        }?;
        // Its queued agent works its issues.
        daemon.links().settle_agent(&space_id);
        Ok(())
    }

    /// Record `workspace` as the one the starting entry `id` started its
    /// agent in, which must be the one the launch names.
    async fn attach_workspace(&self, id: &QueueEntryId, workspace: Workspace) -> Result<()> {
        let id = id.to_owned();
        let attached = self
            .store
            .write(move |tx| {
                let started = tx.execute(
                    "UPDATE agent_queue SET space_id=?2
                     WHERE id=?1 AND state=?3 AND space_id=?2",
                    params![id, workspace.id, QueueState::Starting],
                )?;
                if started == 1 {
                    blockers::replace_launch(tx, &id, &workspace.id);
                }
                Ok(started)
            })
            .await?;
        ensure!(
            attached == 1,
            "queue entry no longer starts, or starts its agent in another workspace"
        );
        Ok(())
    }

    /// Whether an agent launch in the space, or one of a chat its scoped
    /// process queued that has not recorded the chat, waits in the queue or
    /// starts.
    pub async fn has_queued_launch(&self, space_id: &SpaceId) -> Result<bool> {
        let space_id = space_id.to_owned();
        self.store
            .read(move |db| super::store::has_queued_launch(db, &space_id))
            .await
    }

    /// The workspaces in which an agent launch or restore waits in the queue
    /// or starts.
    pub async fn queued_agent_workspaces(&self) -> Result<HashSet<SpaceId>> {
        self.store
            .read(|db| {
                Ok(db
                    .prepare(
                        "SELECT DISTINCT space_id FROM agent_queue
                         WHERE kind IN (?1,?2)
                            AND space_id IS NOT NULL",
                    )?
                    .query_map(params![QueueKind::Launch, QueueKind::Restore], |row| {
                        row.get(0)
                    })?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await
    }

    /// The workspaces in which an agent launch or restore waits in the queue
    /// or starts, leaving out failed launches, which nothing admits.
    pub async fn admissible_agent_workspaces(&self) -> Result<HashSet<SpaceId>> {
        self.store
            .read(|db| {
                Ok(db
                    .prepare(
                        "SELECT DISTINCT space_id FROM agent_queue
                         WHERE kind IN (?1,?2) AND state<>?3
                            AND space_id IS NOT NULL",
                    )?
                    .query_map(
                        params![QueueKind::Launch, QueueKind::Restore, QueueState::Failed],
                        |row| row.get(0),
                    )?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await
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
        let (entry, text) = (id.to_owned(), error.to_owned());
        let (failed, follow_ups) = (self.store)
            .write(move |tx| super::failures::end_start(tx, &entry, &text))
            .await?;
        self.follow_up(follow_ups);
        let Some(failed) = failed else {
            return Ok(());
        };
        self.tell_failed(daemon, id, &failed, error).await;
        Ok(())
    }

    /// Settle what the entry `id`, which `failed` ended with `error`, leaves
    /// behind, and tell its space's coordinator, or the user, why it did not
    /// start.
    pub(super) async fn tell_failed(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
        failed: &super::failures::Failed,
        error: &str,
    ) {
        self.fail_renewal_started_by(id, error).await;
        if let Some(space) = &failed.space {
            daemon.links().settle_agent(space);
        }
        match (&failed.space, failed.kept) {
            (Some(space), true) => self.tell_launch_failed(daemon, space, error).await,
            (space, _) => {
                (self.tell_queue_failed(daemon, &failed.name, space.as_ref(), error)).await;
            }
        }
    }

    /// Tell that the launch named `name`, of `space` when it opened one,
    /// did not start from the queue with `error`.
    async fn tell_queue_failed(
        &self,
        daemon: &dyn Daemon,
        name: &SpaceName,
        space: Option<&SpaceId>,
        error: &str,
    ) {
        // A launch that opened no workspace has its name alone, which no
        // workspace's identifies since names repeat.
        let (kind, message) = (
            AlertKind::QueueFailed,
            format!("{name} did not start from the agent queue: {error}"),
        );
        match space {
            Some(space) => {
                daemon
                    .alerts()
                    .notify_space(name, space, kind, message)
                    .await
            }
            None => daemon.alerts().notify(Some(name), kind, message).await,
        }
    }

    /// The agent a queued launch started takes over the slot its entry kept,
    /// and what made the launch. Only that launch's agent names the entry, so
    /// another agent registering in the same workspace leaves it starting. The
    /// workspace is recorded as the one the launch started in as the entry
    /// goes, so a client that no longer finds the entry finds the workspace.
    pub async fn consume_queue_entry(
        &self,
        id: &QueueEntryId,
        workspace_id: &SpaceId,
    ) -> Option<LaunchSource> {
        let (entry, workspace) = (id.to_owned(), workspace_id.to_owned());
        let consumed = self
            .store
            .write(move |tx| {
                let record: Option<String> = tx
                    .query_row(
                        "SELECT record FROM queue_entries WHERE entry_id=?1",
                        [&entry],
                        |row| row.get(0),
                    )
                    .optional()?;
                let deleted = super::store::delete_entries(
                    tx,
                    "DELETE FROM agent_queue WHERE id=?1 AND space_id=?2 AND state=?3
                        RETURNING execution_id",
                    params![entry, workspace, QueueState::Starting],
                )?;
                let Some(record) = record.filter(|_| deleted == 1) else {
                    return Ok(None);
                };
                super::started::record(tx, &entry, &workspace, crate::time::UnixTime::now());
                Ok(Some(record))
            })
            .await;
        let source = consumed.unwrap_or_else(|error| {
            crate::log!("agent queue: {error:#}");
            None
        })?;
        // The entry is consumed whatever its source holds: one this build
        // cannot read is left out of the agent's start.
        super::store::plans::read_source(&source)
            .inspect_err(|error| crate::log!("launch source of {id} not read: {error:#}"))
            .ok()
            .flatten()
    }

    /// The issues the queue's launches start on.
    pub async fn queued_issues(&self) -> Result<HashSet<ItemRef>> {
        self.store.read(|db| super::store::queued_issues(db)).await
    }

    /// The issue and the PR each of the queue's launches starts on, by its
    /// entry.
    pub async fn queued_items(&self) -> Result<Vec<(QueueEntryId, super::store::PlannedItem)>> {
        self.store.read(|db| super::store::queued_items(db)).await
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
fn all_entries(db: &rusqlite::Connection) -> Result<Vec<QueueEntry>> {
    Ok(db
        .prepare(&format!(
            "SELECT {ENTRY_COLUMNS} FROM agent_queue ORDER BY seq"
        ))?
        .query_map([], entry)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The entries of the `shoal run` commands and seed builds among
/// `oneshots`, each named after its space: a command's the space it runs
/// in, a seed build's its task space.
fn waiting_commands(db: &Read<'_>, oneshots: Vec<WaitingOneShot>) -> Result<Vec<QueueEntry>> {
    let mut entries = Vec::new();
    for oneshot in oneshots {
        let OneShotWork::Measured(measured) = oneshot.work else {
            continue;
        };
        let serving = oneshot.serving.map(|serving| serving.space);
        let (kind, space, command) = match (measured.kind.clone(), serving) {
            (MeasuredKind::Command(command), Some(space)) => {
                (QueueKind::Command, space, Some(command.to_string()))
            }
            (MeasuredKind::SeedBuild(space), _) => (QueueKind::SeedBuild, space, None),
            (MeasuredKind::Command(_), None) => continue,
        };
        let Some(name) = shoal_store::space_records::name_of(db.state(), &space) else {
            continue;
        };
        entries.push(QueueEntry {
            id: oneshot.id,
            kind,
            repository_id: Some(oneshot.repository),
            name,
            agent: crate::agent::Agent::unchecked(String::new()),
            mode: None,
            narrowing: Default::default(),
            issue_title: None,
            state: QueueState::Queued,
            position: None,
            created_at: oneshot.requested_at,
            space_id: Some(space),
            execution: None,
            queued_by: None,
            blockers: Vec::new(),
            wait: None,
            job: None,
            command,
            estimate: measured.estimate,
            rank: None,
            error: None,
        });
    }
    Ok(entries)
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
/// order of `ranked`, each waiting one numbered and with its rank.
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
    for (position, entry) in waiting.enumerate() {
        entry.position = Some(position + 1);
        entry.rank = ranked.remove(&entry.id).map(|(_, rank)| rank);
    }
    entries
}

#[cfg(test)]
mod tests;
