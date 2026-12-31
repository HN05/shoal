use crate::alerting::Alerting;
use crate::execution::recovery::RecordExt;
use crate::follow_ups::{Call, FollowUps};
use crate::reopening::reopen;
use shoal_core::env::Environment;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::{
    queue_entry_ids::QueueEntryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::agent_ends::EndCause;
use shoal_selectors::Selector;
use shoal_store::operations::OperationId;
use shoal_store::{State, Write};
use std::collections::{BTreeMap, HashSet};

use anyhow::{Context as _, Result, ensure};
use shoal_store::agent_queue::{EntryState, Starts, StoredQueueEntry};

use super::Start;
use super::store::record::StoredEntry;
use super::store::record::{RestoreEntry, StoredQueued};
use super::store::restores;
use super::wake::StillBlocked;
use crate::Agents;
use crate::daemon::{Daemon, Records};
use crate::execution::recovery;
use crate::model::Asleep;
use crate::model::QueueEntry;
use crate::model::Space;
use crate::state::QueueKind;
use crate::state::QueueState;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

#[derive(Clone)]
struct Target {
    id: SpaceId,
    number: SpaceNumber,
    repository: Option<RepositoryId>,
    name: String,
}

impl Target {
    fn of(space: &Space) -> Self {
        Self {
            id: space.id.clone(),
            number: space.number,
            repository: space.repository_id().cloned(),
            name: space.name.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StoppedStart {
    Queued,
    AtOnce,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asker {
    Resume,
    Conversion(OperationId),
}

struct Restore {
    id: QueueEntryId,
    target: Target,
    agent: crate::agent::Agent,
    execution: ExecutionId,
    env: BTreeMap<String, String>,
    asleep: Option<Asleep>,
    state: EntryState,
    updated: bool,
}

impl Restore {
    fn new(
        target: Target,
        execution: &ExecutionId,
        agent: &crate::agent::Agent,
        env: &BTreeMap<String, String>,
        asleep: Option<Asleep>,
    ) -> Result<Self> {
        Ok(Self {
            id: QueueEntryId::generate(),
            target,
            agent: agent.to_owned(),
            execution: execution.to_owned(),
            env: env.clone(),
            asleep,
            state: EntryState::Queued,
            updated: false,
        })
    }

    fn automatic(&self) -> bool {
        self.asleep.is_some()
    }

    fn starting(self, id: QueueEntryId, updated: bool) -> Self {
        Self {
            id,
            state: EntryState::Starting,
            updated,
            ..self
        }
    }
}

/// A restore already recorded for its execution keeps its place, and a resume
/// makes it no longer automatic; a restore that starts at once refuses it. Its
/// execution must have ended, since a recorded one runs or is unresolved,
/// unless its wrapper waits to restore it.
fn insert(tx: &Write<'_>, restore: &Restore) -> Result<()> {
    if !shoal_store::spaces::lacks_worktree(&tx.state(), &restore.target.id) {
        shoal_store::require_ready(&tx.state(), &restore.target.id)
            .context("restore agents in a ready workspace")?;
    }
    if restore.state == EntryState::Queued && keep_wrapper_restore(tx, restore)? {
        return Ok(());
    }
    ensure!(
        shoal_store::executions::get(&tx.state(), &restore.execution).is_none(),
        "execution {} has not ended; stop it with shoal stop {} first",
        restore.execution,
        Selector::from(restore.target.number)
    );
    ensure!(
        restore.state == EntryState::Queued
            || super::store::restore_of(&tx.state(), &restore.execution).is_none(),
        "the restore of {} is already in the agent queue",
        restore.target.name
    );
    let now = crate::time::UnixTime::now();
    let record = StoredEntry {
        seen_at: Some(now),
        cause: restore.asleep.as_ref().map(|asleep| asleep.cause.clone()),
        between_turns: (restore.asleep.as_ref()).is_some_and(|asleep| asleep.between_turns),
        ..StoredEntry::new(
            restore.target.name.clone().into(),
            restore.agent.clone(),
            now,
        )
    };
    if let Some(queued) = super::store::restore_of(&tx.state(), &restore.execution) {
        update_kept(tx, &queued, restore)?;
        return Ok(());
    }
    let row = StoredQueueEntry {
        id: restore.id.clone(),
        number: super::store::record::next_number(tx),
        state: restore.state,
        starts: Starts::Restore {
            execution_id: restore.execution.clone(),
        },
        repository_id: restore.target.repository.clone(),
        space_id: Some(restore.target.id.clone()),
        scope_space_id: None,
    };
    let queued = StoredQueued::Restore(RestoreEntry {
        entry: record,
        env: Some(restore.env.clone()),
        automatic: restore.automatic(),
    });
    super::store::record::insert(tx, row, queued);
    if restore.state == EntryState::Starting {
        let (space, execution) = (&restore.target.id, &restore.execution);
        crate::first_turns::restoring(tx, space, execution, restore.updated);
    }
    Ok(())
}

/// It stays automatic only while `restore` is. Returns whether the wrapper has
/// one.
fn keep_wrapper_restore(db: &Write<'_>, restore: &Restore) -> Result<bool> {
    let Some(id) = wrapper_restore(&db.state(), &restore.execution) else {
        return Ok(false);
    };
    update_kept(db, &id, restore)
}

/// It stays automatic only while `restore` is. Returns whether it was there.
fn update_kept(db: &Write<'_>, id: &QueueEntryId, restore: &Restore) -> Result<bool> {
    let automatic = restore.automatic();
    super::store::record::update_queued(db, id, |queued| {
        if let StoredQueued::Restore(kept) = queued {
            kept.automatic &= automatic;
        }
    })
}

struct RequestedRestore {
    space: Target,
    execution: ExecutionId,
    env: BTreeMap<String, String>,
}

fn requested_restores(state: &State, records: &dyn Records) -> Vec<RequestedRestore> {
    let recorded = recorded_executions(state);
    let mut requested = Vec::new();
    for space in open_spaces(state, records) {
        let requests = crate::saved_agents::rows::restore_requests(state, &space.id);
        for (execution, env) in requests {
            if !recorded.contains(&execution) {
                requested.push(RequestedRestore {
                    space: space.clone(),
                    execution,
                    env,
                });
            }
        }
    }
    requested
}

/// Counts those whose execution has yet to end. None where the space is not
/// open, whose agents wait for `shoal resume`.
fn requests_queued_in_time(state: &State, records: &dyn Records, id: &SpaceId) -> Vec<ExecutionId> {
    if !open_spaces(state, records)
        .iter()
        .any(|space| space.id == *id)
    {
        return Vec::new();
    }
    crate::saved_agents::rows::restore_requests(state, id)
        .into_iter()
        .map(|(execution, _)| execution)
        .collect()
}

pub(super) fn restore_requested(state: &State, records: &dyn Records) -> bool {
    !requested_restores(state, records).is_empty()
}

/// Stopped agents restore on their own there.
fn open_spaces(state: &State, records: &dyn Records) -> Vec<Target> {
    let mut open = Vec::new();
    for space in shoal_store::spaces::all_facts(state) {
        if space.open() && !records.spaces().space_done(state, &space.id) {
            open.push(Target {
                id: space.id,
                number: space.number,
                repository: space.repository,
                name: space.name,
            });
        }
    }
    open
}

fn recorded_executions(state: &State) -> HashSet<ExecutionId> {
    (shoal_store::executions::all(state).into_iter())
        .map(|execution| execution.id.clone())
        .collect()
}

/// Requires the queue gate, which keeps restores in the queue, and a restart
/// from recording its own, until it is released.
pub(crate) fn queued_restore_workspaces(state: &State) -> Result<HashSet<SpaceId>> {
    let mut pending = restoring_workspaces(state);
    pending.extend(crate::restarts::record::renewing_spaces(state)?);
    Ok(pending)
}

fn restoring_workspaces(state: &State) -> HashSet<SpaceId> {
    (restores(state).into_iter())
        .map(|queued| queued.space)
        .collect()
}

fn stopped_restores(state: &State) -> HashSet<ExecutionId> {
    (restores(state).into_iter())
        .filter(|queued| queued.restore.env.is_some())
        .map(|queued| queued.execution)
        .collect()
}

fn space_restores(state: &State, id: &SpaceId) -> Vec<(ExecutionId, bool)> {
    (shoal_store::agent_queue::of_space(state, id).into_iter())
        .filter_map(|entry| {
            let starting = entry.state == EntryState::Starting;
            Some((entry.execution()?.clone(), starting))
        })
        .collect()
}

fn waiting_restores(state: &State) -> Vec<(QueueEntryId, SpaceId, ExecutionId)> {
    (restores(state).into_iter())
        .filter(|queued| queued.restore.env.is_some() && queued.state == QueueState::Queued)
        .map(|queued| (queued.id, queued.space, queued.execution))
        .collect()
}

fn orphaned_restores(state: &State) -> Vec<(SpaceId, ExecutionId)> {
    (restores(state).into_iter())
        .filter(|queued| queued.restore.env.is_none())
        .filter(|queued| shoal_store::executions::get(state, &queued.execution).is_none())
        .map(|queued| (queued.space, queued.execution))
        .collect()
}

fn take_over(
    db: &Write<'_>,
    execution: &ExecutionId,
    record: Option<&recovery::Record>,
    inherited: &Environment,
) -> Result<()> {
    let Some(record) = record else {
        let restore = super::store::restore_of(&db.state(), execution);
        super::store::remove_entries(db, restore.as_slice())?;
        return Ok(());
    };
    let env = crate::terminal::detached_start_environment(record.origin.as_ref(), inherited);
    adopt(db, execution, &env, &asleep(record))
}

fn adopt(
    db: &Write<'_>,
    execution: &ExecutionId,
    env: &BTreeMap<String, String>,
    asleep: &Asleep,
) -> Result<()> {
    let Some(id) = wrapper_restore(&db.state(), execution) else {
        return Ok(());
    };
    if !super::store::wait_again(db, &id) {
        return Ok(());
    }
    super::store::record::update_queued(db, &id, |queued| {
        if let StoredQueued::Restore(restore) = queued {
            restore.env = Some(env.clone());
            let automatic = restore.automatic;
            restore.entry.cause = automatic.then(|| asleep.cause.clone());
            restore.entry.between_turns = automatic && asleep.between_turns;
        }
    })?;
    Ok(())
}

fn wrapper_restore(state: &State, execution: &ExecutionId) -> Option<QueueEntryId> {
    (restores(state).into_iter())
        .find(|queued| queued.execution == *execution && queued.restore.env.is_none())
        .map(|queued| queued.id)
}

pub(super) struct AutomaticRestore {
    id: QueueEntryId,
    space: SpaceId,
    name: SpaceName,
    execution: ExecutionId,
    agent: crate::agent::Agent,
}

pub(super) fn automatic_restores(records: &State, state: QueueState) -> Vec<AutomaticRestore> {
    (restores(records).into_iter())
        .filter(|queued| {
            queued.state == state && queued.restore.env.is_some() && queued.restore.automatic
        })
        .map(|queued| AutomaticRestore {
            id: queued.id,
            space: queued.space,
            name: queued.restore.entry.name,
            execution: queued.execution,
            agent: queued.restore.entry.agent,
        })
        .collect()
}

fn resolved_restores(state: &State) -> Vec<QueueEntryId> {
    (waiting_restores(state).into_iter())
        .filter(|(_, _, execution)| saved_agent(state, execution).is_none())
        .map(|(id, ..)| id)
        .collect()
}

pub(super) fn saved_record(state: &State, execution: &ExecutionId) -> Option<recovery::Record> {
    match crate::saved_agents::rows::of_execution(state, execution)?
        .1
        .value
    {
        recovery::SavedValue::Stopped(record) => Some(*record),
        _ => None,
    }
}

/// A record that names no cause stopped for an unknown one.
pub(super) fn asleep(record: &recovery::Record) -> Asleep {
    let cause = record.cause.clone().unwrap_or(EndCause::Unknown);
    let between_turns = record.between_turns() || cause == EndCause::Blocked;
    Asleep::new(cause, between_turns)
}

fn converted(state: &State, execution: &ExecutionId) -> bool {
    let saved = crate::saved_agents::rows::of_execution(state, execution);
    saved.is_some_and(|(_, entry)| {
        matches!(entry.value, recovery::SavedValue::LastSession(last) if last.converted)
    })
}

fn saved_agent(state: &State, execution: &ExecutionId) -> Option<crate::agent::Agent> {
    let saved = crate::saved_agents::rows::of_execution(state, execution);
    saved.and_then(|(_, entry)| entry.agent().cloned())
}

fn requeue_starts(db: &Write<'_>, ids: &[QueueEntryId]) -> Result<()> {
    for id in ids {
        super::store::return_start(db, id);
    }
    Ok(())
}

fn delete_waiting(db: &Write<'_>, ids: &[QueueEntryId]) -> Result<Vec<QueueEntryId>> {
    let state = db.state();
    let waiting: Vec<QueueEntryId> = (ids.iter())
        .filter(|id| {
            shoal_store::agent_queue::get(&state, id)
                .is_some_and(|entry| entry.state == EntryState::Queued)
        })
        .cloned()
        .collect();
    super::store::remove_entries(db, &waiting)?;
    Ok(waiting)
}

pub(super) fn leave_restores(
    tx: &Write<'_>,
    alerting: &Alerting,
    left: &[AutomaticRestore],
) -> Result<FollowUps> {
    let ids: Vec<_> = left.iter().map(|restore| restore.id.clone()).collect();
    let deleted = delete_waiting(tx, &ids)?;
    let mut notices = FollowUps::default();
    for restore in left.iter().filter(|restore| deleted.contains(&restore.id)) {
        notices = notices.and(tell_restore_left(tx, alerting, restore)?);
    }
    Ok(notices)
}

fn tell_restore_left(
    tx: &Write<'_>,
    alerting: &Alerting,
    restore: &AutomaticRestore,
) -> Result<FollowUps> {
    let space = shoal_store::spaces::shown(&tx.state(), &restore.space);
    let message = format!(
        "Automatic recovery is disabled, so {} stays stopped; `shoal resume {space}` restores it",
        restore.agent
    );
    let (name, id) = (&restore.name, &restore.space);
    alerting.notify_space(tx, (name, id), AlertKind::RecoveryBlocked, message)
}

impl Agents {
    /// Queueing it again, or one its waiting wrapper carries out, keeps its
    /// place, and the agent no longer waits for an update or healthy readings
    /// there.
    pub async fn queue_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
    ) -> Result<QueueEntry> {
        let asked = (StoppedStart::Queued, Asker::Resume);
        (self
            .add_stopped_restore(daemon, workspace, execution, env, asked)
            .await?)
            .context("the resumed agent's restore was not queued")
    }

    pub async fn start_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
    ) -> Result<QueueEntry> {
        let asked = (StoppedStart::AtOnce, Asker::Resume);
        (self
            .add_stopped_restore(daemon, workspace, execution, env, asked)
            .await?)
            .context("the resumed agent's restore was not queued")
    }

    /// A stop records that it holds the agent before it cancels what the queue
    /// holds, so it keeps this restore out or finds it.
    pub async fn start_converted_restore(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        (conversion, execution): (OperationId, &ExecutionId),
        env: BTreeMap<String, String>,
    ) -> Result<Option<QueueEntry>> {
        let asked = (StoppedStart::AtOnce, Asker::Conversion(conversion));
        self.add_stopped_restore(daemon, workspace, execution, env, asked)
            .await
    }

    /// Asking for it withdraws the workspace's completion, since the work is
    /// not finished.
    async fn add_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
        asked: (StoppedStart, Asker),
    ) -> Result<Option<QueueEntry>> {
        let space = daemon.spaces().space(space).await?;
        let id = space.id.clone();
        self.follow_up(
            daemon,
            FollowUps::call(Call::StillBlocked(id, StillBlocked::Resumed)),
        )
        .await;
        let recorded = self
            .record_stopped_restore(daemon, &space, execution, env, asked)
            .await?;
        let Some((entry, follow_ups)) = recorded else {
            return Ok(None);
        };
        self.follow_up(daemon, follow_ups).await;
        entry.map(Some)
    }

    /// Returns its entry, or why reading or starting it failed after the
    /// commit, beside the commit's follow-ups.
    async fn record_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
        (start, asker): (StoppedStart, Asker),
    ) -> Result<Option<(Result<QueueEntry>, FollowUps)>> {
        let agent = saved_agent(&self.store.state(), execution)
            .with_context(|| format!("{} has no stopped agent {execution}", space.name))?;
        let restore = Restore::new(Target::of(space), execution, &agent, &env, None)?;
        // Before the queue gate, which recording a completion waits for
        // under the space's item claim.
        let reopening = daemon.completions().prepare_reopen(&space.id).await?;
        // Read the entry before dispatch can start it and its agent take it.
        let _gate = self.claim_admission().await?;
        let (id, completions) = (space.id.clone(), self.completions.clone());
        let reopened = reopening.space;
        let (records, saved) = (self.records.clone(), execution.clone());
        let follow_ups = self
            .store
            .write(move |tx| {
                if let Asker::Conversion(conversion) = asker
                    && !(records.spaces()).conversion_restarts(
                        &tx.state(),
                        &id,
                        conversion,
                        &saved,
                    )?
                {
                    return Ok(None);
                }
                insert(tx, &restore)?;
                let reopened = reopen(tx, &*completions, reopened.as_ref())?;
                Ok(Some(reopened.and(FollowUps::settle(&id))))
            })
            .await?;
        drop(reopening.claim);
        let Some(follow_ups) = follow_ups else {
            return Ok(None);
        };
        let entry = self.start_recorded_restore(daemon, execution, start).await;
        Ok(Some((entry, follow_ups)))
    }

    async fn start_recorded_restore(
        &self,
        daemon: &dyn Daemon,
        execution: &ExecutionId,
        start: StoppedStart,
    ) -> Result<QueueEntry> {
        let entry = self
            .queue_entries(daemon)
            .await?
            .into_iter()
            .find(|entry| entry.execution.as_ref() == Some(execution))
            .context("the restore already left the agent queue")?;
        match start == StoppedStart::AtOnce && entry.state == QueueState::Queued {
            true => self.start_waiting(daemon, entry, false).await,
            false => Ok(entry),
        }
    }

    /// It starts at once in the slot the agent kept while its record waits.
    /// `starts` records what the entry starts in the same transaction, and its
    /// error refuses the entry. Requires the queue gate.
    pub async fn admit_stopped_restore(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &Space,
        execution: &ExecutionId,
        id: QueueEntryId,
        starts: impl FnOnce(&Write<'_>, &QueueEntryId) -> Result<crate::follow_ups::FollowUps>
        + Send
        + 'static,
    ) -> Result<Start> {
        let record = saved_record(&self.store.state(), execution)
            .with_context(|| format!("{} has no stopped agent {execution}", space.name))?;
        let env = crate::terminal::detached_start_environment(
            record.origin.as_ref(),
            self.config.inherited(),
        );
        let updated = super::dispatch::updates::updates_recorded(daemon, &space.id).await;
        let restore = Restore::new(Target::of(space), execution, &record.agent, &env, None)?
            .starting(id, updated);
        let start = Start {
            id: restore.id.clone(),
            name: space.name.clone(),
            env,
        };
        let follow_ups = (self.store)
            .write(move |tx| {
                // First, so a start it refuses never meets the queue's.
                let follow_ups = starts(tx, &restore.id)?;
                insert(tx, &restore)?;
                Ok(follow_ups)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(start)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn requeue_failed_restore_for_test(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &Space,
        agent: &crate::agent::Agent,
        execution: &ExecutionId,
    ) -> Result<()> {
        let _gate = self.claim_admission().await?;
        let (space, agent, execution) = (space.clone(), agent.clone(), execution.clone());
        let inherited = self.config.inherited().clone();
        (self.write_saved(daemon, move |tx| {
            let follow_ups = requeue_failed_restore(tx, &space, &agent, &execution, &inherited)?;
            Ok(((), follow_ups))
        }))
        .await
    }

    pub fn restores_underway(&self, id: &SpaceId) -> HashSet<ExecutionId> {
        let state = self.store.state();
        let queued = (restores(&state).into_iter())
            .filter(|queued| queued.space == *id)
            .map(|queued| queued.execution);
        let requested = requests_queued_in_time(&state, &*self.records, id);
        queued.chain(requested).collect()
    }

    /// A done space's agent waits until `shoal resume` names its space.
    pub async fn queue_requested_restores(&self, daemon: &dyn crate::daemon::Daemon) {
        let requested = requested_restores(&self.store.state(), &*self.records);
        for RequestedRestore {
            space,
            execution,
            env,
        } in requested
        {
            self.queue_requested_restore(daemon, space, execution, env)
                .await;
        }
    }

    /// Forgets the request in the same transaction. One that cannot be queued
    /// stays without holding back the others.
    async fn queue_requested_restore(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: Target,
        execution: ExecutionId,
        env: BTreeMap<String, String>,
    ) {
        let queued = self.write_saved(daemon, move |tx| {
            let Some(record) = saved_record(&tx.state(), &execution) else {
                return Ok(((), crate::follow_ups::FollowUps::default()));
            };
            let asleep = Some(asleep(&record));
            let restore = Restore::new(space, &execution, &record.agent, &env, asleep)?;
            insert(tx, &restore)?;
            let follow_ups = crate::saved_agents::rows::clear_restore_request(tx, &execution)?;
            Ok(((), follow_ups))
        });
        if let Err(error) = queued.await {
            crate::log!("agent queue: cannot queue a requested restore: {error:#}");
        }
    }

    /// A wrapper is gone once its execution has ended. A restore whose record
    /// is gone is forgotten, and one whose record cannot be read waits.
    pub async fn adopt_orphaned_restores(&self) -> Result<()> {
        let inherited = self.config.inherited().clone();
        (self.store)
            .write(move |db| {
                for (_, execution) in orphaned_restores(&db.state()) {
                    let record = saved_record(&db.state(), &execution);
                    take_over(db, &execution, record.as_ref(), &inherited)?;
                }
                Ok(())
            })
            .await
    }

    /// Applies while `[machine.overload.recovery]` is disabled, as their
    /// waiting wrappers leave theirs. The agents' records stay.
    pub async fn leave_unrecovered_restores(&self, daemon: &dyn Daemon) -> Result<()> {
        if self.config.current().machine.overload.recovery.enabled {
            return Ok(());
        }
        let left = self.load_restores(QueueState::Queued).await?;
        if left.is_empty() {
            return Ok(());
        }
        let alerting = self.alerting().await;
        let follow_ups = self
            .store
            .write(move |db| leave_restores(db, &alerting, &left))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// The healthy readings that admitted them were the previous daemon's, so
    /// they wait for this one's, as a reattaching wrapper's restore does.
    pub async fn return_recovery_starts(&self) -> Result<()> {
        let starts = automatic_restores(&self.store.state(), QueueState::Starting);
        let mut ids = Vec::new();
        for restore in starts {
            if self
                .restores_on_recovery(&restore.space, &restore.execution)
                .await?
            {
                ids.push(restore.id);
            }
        }
        self.store.write(move |db| requeue_starts(db, &ids)).await
    }

    async fn load_restores(&self, state: QueueState) -> Result<Vec<AutomaticRestore>> {
        let records = self.store.state();
        let mut restores = automatic_restores(&records, state);
        restores.retain(|restore| {
            let stopped = super::wake::stopped_in(&records, &restore.execution);
            stopped == super::wake::Stopped::ForLoad
        });
        Ok(restores)
    }

    pub async fn forget_resolved_restores(&self) -> Result<()> {
        self.store
            .write(|db| delete_waiting(db, &resolved_restores(&db.state())).map(drop))
            .await
    }

    pub async fn cancel_stopped_restores(
        &self,
        daemon: &dyn Daemon,
        workspace_id: &SpaceId,
        cause: &EndCause,
    ) -> Result<()> {
        let _gate = self.claim_admission().await?;
        let (id, cause) = (workspace_id.to_owned(), cause.clone());
        let failures = self.restarts.failures.clone();
        (self.write_saved(daemon, move |tx| {
            Ok((
                (),
                super::cancelled_restores::cancel_restores(tx, &id, &cause, &failures)?,
            ))
        }))
        .await
    }

    pub(crate) async fn name_cancelled_restore(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        entry: &QueueEntry,
    ) {
        if entry.kind != QueueKind::Restore {
            return;
        }
        let Some(execution) = entry.execution.clone() else {
            return;
        };
        let named = self.write_saved(daemon, move |db| {
            let cause = EndCause::RestoreCancelled;
            let follow_ups = crate::saved_agents::rows::name_cancellation(db, &execution, &cause)?;
            Ok(((), follow_ups))
        });
        if let Err(error) = named.await {
            crate::log!("why a restore was cancelled is unsaved: {error:#}");
        }
    }

    pub async fn queued_stopped_restores(&self) -> Result<HashSet<ExecutionId>> {
        Ok(stopped_restores(&self.store.state()))
    }

    /// Counts a restore that starts now, or one that continues the session a
    /// conversion kept for its new place.
    pub async fn restores_moved_agent(&self, id: &SpaceId) -> Result<bool> {
        let state = self.store.state();
        let mut restores = space_restores(&state, id).into_iter();
        Ok((restores).any(|(execution, starting)| starting || converted(&state, &execution)))
    }

    pub async fn restores_stopped_agent(&self, id: &QueueEntryId) -> Result<bool> {
        let state = self.store.state();
        Ok(matches!(super::store::record::get(&state, id),
            Some(StoredQueued::Restore(restore)) if restore.env.is_some()))
    }
}

/// The wrapper exited after its restore was admitted but before the agent
/// started, as one whose binary an upgrade removed may. Runs in the transaction
/// that records that end. Requires the queue gate.
pub fn requeue_failed_restore(
    tx: &Write<'_>,
    space: &Space,
    agent: &crate::agent::Agent,
    execution: &ExecutionId,
    inherited: &Environment,
) -> Result<crate::follow_ups::FollowUps> {
    let record = saved_record(&tx.state(), execution)
        .with_context(|| format!("execution {execution} saved no agent to restore"))?;
    let env = crate::terminal::detached_start_environment(record.origin.as_ref(), inherited);
    let asleep = Some(asleep(&record));
    let restore = Restore::new(Target::of(space), execution, agent, &env, asleep)?;
    // Healthy readings admitted the restore that failed.
    let follow_ups = crate::saved_agents::rows::clear_load_mark(tx, execution)?;
    insert(tx, &restore)?;
    Ok(follow_ups)
}

pub fn failed_restore_message(
    agent: &crate::agent::Agent,
    code: i32,
    error: Option<&str>,
) -> String {
    let error = error.map(|error| format!(": {error}")).unwrap_or_default();
    format!(
        "Restore of {agent} failed with exit code {code}{error}; its restore waits in the agent queue"
    )
}

#[cfg(any(test, feature = "test-support"))]
impl Agents {
    pub async fn record_stopped_restore_for_test(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        execution: &ExecutionId,
    ) -> Result<FollowUps> {
        let space = daemon.spaces().space(space).await?;
        let asked = (StoppedStart::Queued, Asker::Resume);
        let recorded =
            self.record_stopped_restore(daemon, &space, execution, BTreeMap::new(), asked);
        let (_, follow_ups) = (recorded.await?).context("the restore was not queued")?;
        Ok(follow_ups)
    }
}

#[cfg(test)]
mod tests;
