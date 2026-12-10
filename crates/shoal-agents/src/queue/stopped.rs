//! Restores of stopped agents and last sessions that the daemon starts, rather
//! than a waiting wrapper. `docs/design/queue.md` says what each waits for.
use crate::execution::recovery::RecordExt;
use shoal_core::env::Environment;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::{
    queue_entry_ids::QueueEntryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::agent_ends::EndCause;
use shoal_selectors::Selector;
use shoal_store::{Read, State, Write};
use std::collections::{BTreeMap, HashSet};

use anyhow::{Context as _, Result, ensure};
use rusqlite::{Connection, params};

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

/// The space a stopped agent restores in.
#[derive(Clone)]
struct Target {
    id: SpaceId,
    number: SpaceNumber,
    /// Its repository; none for a chat without one.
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

/// How a restore of a stopped agent that a resume asks for starts: at once
/// where `now`, and ahead of the builds that wait for memory where the user
/// asked for it, `by_user`.
#[derive(Debug, Clone, Copy)]
struct StoppedStart {
    now: bool,
    by_user: bool,
}

/// A stopped agent's restore to record.
struct Restore {
    id: QueueEntryId,
    target: Target,
    agent: crate::agent::Agent,
    execution: ExecutionId,
    env: BTreeMap<String, String>,
    /// Why Shoal put the agent to sleep and what wakes it, when Shoal queued it
    /// on its own rather than `shoal resume`.
    asleep: Option<Asleep>,
    /// Whether the user asked for it, so it starts ahead of the builds that
    /// wait for memory.
    by_user: bool,
    /// Queued, or starting at once.
    state: QueueState,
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
            by_user: false,
            state: QueueState::Queued,
        })
    }

    /// The restore, asked for by the user where `by_user`.
    fn asked(self, by_user: bool) -> Self {
        Self { by_user, ..self }
    }

    fn automatic(&self) -> bool {
        self.asleep.is_some()
    }

    /// The restore, admitted as the entry `id` as it is recorded.
    fn starting(self, id: QueueEntryId) -> Self {
        Self {
            id,
            state: QueueState::Starting,
            ..self
        }
    }
}

/// Record `restore` behind the work already waiting. A restore already recorded
/// for its execution keeps its place, and a resume makes it no longer
/// automatic; a restore that starts at once refuses it. Its space must be a
/// ready workspace or a chat. Its execution must have ended, since a recorded
/// one runs or is unresolved, unless its wrapper waits to restore it.
fn insert(tx: &Write<'_>, restore: &Restore) -> Result<()> {
    if !shoal_store::spaces::is_chat(tx, &restore.target.id)? {
        shoal_store::require_ready(tx, &restore.target.id)
            .context("restore agents in a ready workspace")?;
    }
    if restore.state == QueueState::Queued && keep_wrapper_restore(tx, restore)? {
        return Ok(());
    }
    ensure!(
        !shoal_store::exists(
            tx,
            "SELECT 1 FROM executions WHERE id=?1",
            [&restore.execution],
        )?,
        "execution {} has not ended; stop it with shoal stop {} first",
        restore.execution,
        Selector::from(restore.target.number)
    );
    ensure!(
        restore.state == QueueState::Queued
            || !shoal_store::exists(
                tx,
                "SELECT 1 FROM agent_queue WHERE execution_id=?1",
                [&restore.execution],
            )?,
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
    // A restore of the execution recorded already keeps its place, Shoal's
    // own only while this one is too.
    if let Some(queued) = record_restore_of(tx, &restore.execution)? {
        update_kept(tx, &queued, restore)?;
        return Ok(());
    }
    tx.execute(
        "INSERT INTO agent_queue(id,kind,repository_id,execution_id,state,space_id)
         VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            restore.id,
            QueueKind::Restore,
            restore.target.repository,
            restore.execution,
            restore.state,
            restore.target.id,
        ],
    )?;
    let queued = StoredQueued::Restore(RestoreEntry {
        entry: record,
        env: Some(restore.env.clone()),
        automatic: restore.automatic(),
        by_user: restore.by_user,
    });
    super::store::record::put(tx, &restore.id, &queued)?;
    Ok(())
}

/// Keep the restore a waiting wrapper carries out for `restore`'s execution
/// in place, no longer automatic unless `restore` is, returning whether the
/// wrapper has one.
fn keep_wrapper_restore(db: &Write<'_>, restore: &Restore) -> Result<bool> {
    let Some(id) = wrapper_restore(db, &restore.execution)? else {
        return Ok(false);
    };
    update_kept(db, &id, restore)
}

/// Keep the queued restore `id` of `restore`'s execution in place, no
/// longer automatic unless `restore` is, and the user's once `restore` is,
/// returning whether it was there.
fn update_kept(db: &Write<'_>, id: &QueueEntryId, restore: &Restore) -> Result<bool> {
    let (automatic, by_user) = (restore.automatic(), restore.by_user);
    super::store::record::update_queued(db, id, |queued| {
        if let StoredQueued::Restore(kept) = queued {
            kept.automatic &= automatic;
            kept.by_user |= by_user;
        }
    })
}

/// The entry of `execution`'s restore, while it is in the queue.
fn record_restore_of(db: &Connection, execution: &ExecutionId) -> Result<Option<QueueEntryId>> {
    super::store::restore_of(db, execution)
}

/// A restore a stopped agent requested, which the queue records once its
/// execution has ended.
struct RequestedRestore {
    space: Target,
    execution: ExecutionId,
    env: BTreeMap<String, String>,
}

/// The restores that stopped agents of open spaces requested and whose
/// execution has ended, which the agent queue's pass queues.
fn requested_restores(db: &Read<'_>, records: &dyn Records) -> Result<Vec<RequestedRestore>> {
    let recorded = recorded_executions(db)?;
    let mut requested = Vec::new();
    for space in open_spaces(db, records)? {
        let requests = crate::saved_agents::rows::restore_requests(db.state(), &space.id);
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
    Ok(requested)
}

/// The executions of the stopped agents of the space `id` that requested a
/// restore, which the agent queue's pass queues once each has ended: none
/// where the space is not open, whose agents wait for `shoal resume`.
fn requests_queued_in_time(
    db: &Read<'_>,
    records: &dyn Records,
    id: &SpaceId,
) -> Result<Vec<ExecutionId>> {
    if !open_spaces(db, records)?
        .iter()
        .any(|space| space.id == *id)
    {
        return Ok(Vec::new());
    }
    let requests = crate::saved_agents::rows::restore_requests(db.state(), id);
    Ok(requests
        .into_iter()
        .map(|(execution, _)| execution)
        .collect())
}

/// Whether a stopped agent of an open space requested a restore that the
/// agent queue's pass would queue now.
pub(super) fn restore_requested(db: &Read<'_>, records: &dyn Records) -> Result<bool> {
    Ok(!requested_restores(db, records)?.is_empty())
}

/// The ready workspaces and the chats whose assignment is not done, where
/// stopped agents restore on their own.
fn open_spaces(db: &Read<'_>, records: &dyn Records) -> Result<Vec<Target>> {
    let mut open = Vec::new();
    for space in shoal_store::spaces::all_facts(db)? {
        if space.open() && !records.spaces().space_done(db, &space.id)? {
            open.push(Target {
                id: space.id,
                number: space.number,
                repository: space.repository,
                name: space.name,
            });
        }
    }
    Ok(open)
}

/// The recorded executions, which have not ended.
fn recorded_executions(db: &Connection) -> Result<HashSet<ExecutionId>> {
    Ok(db
        .prepare("SELECT id FROM executions")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The workspaces with a restore in the queue.
fn restoring_workspaces(db: &Connection) -> Result<HashSet<SpaceId>> {
    Ok(db
        .prepare("SELECT DISTINCT space_id FROM agent_queue WHERE kind=?1")?
        .query_map([QueueKind::Restore], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn stopped_restores(db: &Connection) -> Result<HashSet<ExecutionId>> {
    Ok((restores(db)?.into_iter())
        .filter(|queued| queued.restore.env.is_some())
        .map(|queued| queued.execution)
        .collect())
}

/// The stopped agents of the space `id` whose restore is in the queue, with
/// whether it is starting.
fn space_restores(tx: &Connection, id: &SpaceId) -> Result<Vec<(ExecutionId, bool)>> {
    Ok(tx
        .prepare("SELECT execution_id, state=?3 FROM agent_queue WHERE space_id=?1 AND kind=?2")?
        .query_map(
            params![id, QueueKind::Restore, QueueState::Starting],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
        .collect::<rusqlite::Result<_>>()?)
}

/// Each waiting restore the daemon starts: its ID, workspace and execution.
fn waiting_restores(db: &Connection) -> Result<Vec<(QueueEntryId, SpaceId, ExecutionId)>> {
    Ok((restores(db)?.into_iter())
        .filter(|queued| queued.restore.env.is_some() && queued.state == QueueState::Queued)
        .map(|queued| (queued.id, queued.space, queued.execution))
        .collect())
}

/// Each restore whose waiting wrapper is gone, since its execution has
/// ended and no wrapper can reattach to it: its space and execution.
fn orphaned_restores(db: &Connection) -> Result<Vec<(SpaceId, ExecutionId)>> {
    let mut orphaned = Vec::new();
    for queued in restores(db)?
        .into_iter()
        .filter(|queued| queued.restore.env.is_none())
    {
        if shoal_store::find_execution(db, &queued.execution)?.is_none() {
            orphaned.push((queued.space, queued.execution));
        }
    }
    Ok(orphaned)
}

/// Take over the restore of `execution`, whose waiting wrapper is gone, from
/// the agent's `record`, or forget it once the record is gone. The daemon,
/// which inherited `inherited`, starts it.
fn take_over(
    db: &Write<'_>,
    execution: &ExecutionId,
    record: Option<&recovery::Record>,
    inherited: &Environment,
) -> Result<()> {
    let Some(record) = record else {
        super::store::delete_entries(
            db,
            "DELETE FROM agent_queue WHERE execution_id=?1 RETURNING execution_id",
            [execution],
        )?;
        return Ok(());
    };
    let env = crate::terminal::detached_start_environment(record.origin.as_ref(), inherited);
    adopt(db, execution, &env, &asleep(record))
}

/// Hand the restore of `execution`, whose waiting wrapper is gone, back to
/// its place in the queue for the daemon to start with `env`, saying why its
/// agent is asleep while Shoal restores it on its own.
fn adopt(
    db: &Write<'_>,
    execution: &ExecutionId,
    env: &BTreeMap<String, String>,
    asleep: &Asleep,
) -> Result<()> {
    let Some(id) = wrapper_restore(db, execution)? else {
        return Ok(());
    };
    if !super::store::wait_again(db, &id)? {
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

/// The entry of the restore a waiting wrapper carries out for `execution`.
fn wrapper_restore(db: &Connection, execution: &ExecutionId) -> Result<Option<QueueEntryId>> {
    Ok((restores(db)?.into_iter())
        .find(|queued| queued.execution == *execution && queued.restore.env.is_none())
        .map(|queued| queued.id))
}

/// A restore the daemon starts that Shoal queued on its own.
struct AutomaticRestore {
    id: QueueEntryId,
    space: SpaceId,
    name: SpaceName,
    execution: ExecutionId,
    agent: crate::agent::Agent,
}

/// Each restore the daemon starts that Shoal queued on its own, in `state`.
fn automatic_restores(db: &Connection, state: QueueState) -> Result<Vec<AutomaticRestore>> {
    Ok((restores(db)?.into_iter())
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
        .collect())
}

/// The IDs of the waiting restores whose stopped agent or last session is
/// gone.
fn resolved_restores(db: &Read<'_>) -> Result<Vec<QueueEntryId>> {
    let mut resolved = Vec::new();
    for (id, _, execution) in waiting_restores(db)? {
        if saved_agent(db.state(), &execution).is_none() {
            resolved.push(id);
        }
    }
    Ok(resolved)
}

/// The record of the agent stopped as `execution`, if it saved one.
fn saved_record(state: &State, execution: &ExecutionId) -> Option<recovery::Record> {
    match crate::saved_agents::rows::of_execution(state, execution)?
        .1
        .value
    {
        recovery::SavedValue::Stopped(record) => Some(*record),
        _ => None,
    }
}

/// Why the agent whose stop saved `record` is asleep, for a restore Shoal
/// queues on its own. A record that names no cause stopped for an unknown
/// one.
fn asleep(record: &recovery::Record) -> Asleep {
    let cause = record.cause.clone().unwrap_or(EndCause::Unknown);
    let between_turns = record.between_turns() || cause == EndCause::Blocked;
    Asleep::new(cause, between_turns)
}

/// Whether the last session `execution` kept is one a conversion kept, to
/// continue in the space's new place.
fn converted(state: &State, execution: &ExecutionId) -> bool {
    let saved = crate::saved_agents::rows::of_execution(state, execution);
    saved.is_some_and(|(_, entry)| {
        matches!(entry.value, recovery::SavedValue::LastSession(last) if last.converted)
    })
}

/// The agent stopped as `execution`, from its recovery record or else its
/// last session.
fn saved_agent(state: &State, execution: &ExecutionId) -> Option<crate::agent::Agent> {
    let saved = crate::saved_agents::rows::of_execution(state, execution);
    saved.and_then(|(_, entry)| entry.agent().cloned())
}

/// Delete the restores the daemon starts of `workspace_id`'s stopped agents,
/// returning their executions.
fn delete_stopped_restores(db: &Write<'_>, workspace_id: &SpaceId) -> Result<Vec<ExecutionId>> {
    let stopped = (restores(db)?.into_iter())
        .filter(|queued| queued.space == *workspace_id && queued.restore.env.is_some());
    let mut cancelled = Vec::new();
    for queued in stopped {
        super::store::delete_entries(
            db,
            "DELETE FROM agent_queue WHERE id=?1 RETURNING execution_id",
            [queued.id],
        )?;
        cancelled.push(queued.execution);
    }
    Ok(cancelled)
}

/// Return the entries `ids` that still start to their place in the queue.
fn requeue_starts(db: &Write<'_>, ids: &[QueueEntryId]) -> Result<()> {
    for id in ids {
        super::store::return_start(db, id)?;
    }
    Ok(())
}

/// Delete the entries `ids` that still wait; a starting one belongs to its agent.
fn delete_waiting(db: &Write<'_>, ids: &[QueueEntryId]) -> Result<()> {
    for id in ids {
        super::store::delete_entries(
            db,
            "DELETE FROM agent_queue WHERE id=?1 AND state=?2 RETURNING execution_id",
            params![id, QueueState::Queued],
        )?;
    }
    Ok(())
}

impl Agents {
    /// Queue the restore of the agent stopped as `execution` in `workspace`,
    /// or of its last session, which the daemon starts with `env` once
    /// admitted, and return its entry, asked for by the user where
    /// `by_user`. Queueing it again, or one its waiting wrapper carries out,
    /// keeps its place, and the agent no longer waits for an update or
    /// healthy readings there.
    pub async fn queue_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        execution: &ExecutionId,
        (env, by_user): (BTreeMap<String, String>, bool),
    ) -> Result<QueueEntry> {
        let start = StoppedStart {
            now: false,
            by_user,
        };
        (self.add_stopped_restore(daemon, workspace, execution, env, start)).await
    }

    /// Queue the restore as [`Manager::queue_stopped_restore`] does and
    /// start it at once, regardless of the limits.
    pub async fn start_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
    ) -> Result<QueueEntry> {
        let start = StoppedStart {
            now: true,
            by_user: false,
        };
        (self.add_stopped_restore(daemon, workspace, execution, env, start)).await
    }

    /// Queue the restore of the agent stopped as `execution` in `workspace`,
    /// starting it as `start` says, and return its entry. Asking for it
    /// withdraws the workspace's completion, since the work is not finished.
    /// That waits until the queue's gate is released, since recording a
    /// completion takes that gate under the workspace's item claim.
    async fn add_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
        start: StoppedStart,
    ) -> Result<QueueEntry> {
        let space = daemon.spaces().space(space).await?;
        let id = space.id.clone();
        // Read before the restored agent reads its messages.
        (daemon.alerts())
            .tell_still_blocked(&id, StillBlocked::Resumed)
            .await;
        let entry = (self.record_stopped_restore(daemon, &space, execution, env, start)).await?;
        daemon.completions().reopen_for_resume(&id).await;
        // The queued agent works its issues again.
        daemon.links().settle_agent(&id);
        Ok(entry)
    }

    /// Record the restore of the agent stopped as `execution` in `space`,
    /// starting it as `start` says, and return its entry.
    async fn record_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
        StoppedStart { now, by_user }: StoppedStart,
    ) -> Result<QueueEntry> {
        let agent = saved_agent(&self.store.state(), execution)
            .with_context(|| format!("{} has no stopped agent {execution}", space.name))?;
        let restore =
            Restore::new(Target::of(space), execution, &agent, &env, None)?.asked(by_user);
        // Read the entry before dispatch can start it and its agent take it.
        let _gate = self.claim_admission().await?;
        self.store.write(move |tx| insert(tx, &restore)).await?;
        let entry = self
            .queue_entries(daemon)
            .await?
            .into_iter()
            .find(|entry| entry.execution.as_ref() == Some(execution))
            .context("the restore already left the agent queue")?;
        match now && entry.state == QueueState::Queued {
            true => self.start_waiting(daemon, entry, false).await,
            false => Ok(entry),
        }
    }

    /// Record the restore of the agent stopped as `execution` in `workspace`
    /// as the admitted entry `id`, so it starts at once in the slot the
    /// agent kept while its record waits, and return its start, where the
    /// agent ran. `starts` records what the entry starts in the same
    /// transaction, and its error refuses the entry. Requires the queue gate.
    pub async fn admit_stopped_restore(
        &self,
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
        let restore =
            Restore::new(Target::of(space), execution, &record.agent, &env, None)?.starting(id);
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
        self.follow_up(follow_ups);
        Ok(start)
    }

    /// Queue again, as [`requeue_failed_restore`] does, the restore of
    /// `agent`, stopped as `execution` in `space`, for tests that need an
    /// automatic restore in the queue.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn requeue_failed_restore_for_test(
        &self,
        space: &Space,
        agent: &crate::agent::Agent,
        execution: &ExecutionId,
    ) -> Result<()> {
        let _gate = self.claim_admission().await?;
        let (space, agent, execution) = (space.clone(), agent.clone(), execution.clone());
        let inherited = self.config.inherited().clone();
        (self.write_saved(move |tx| {
            let follow_ups = requeue_failed_restore(tx, &space, &agent, &execution, &inherited)?;
            Ok(((), follow_ups))
        }))
        .await
    }

    /// The executions of the stopped agents of the space `id` that come back
    /// without the user: a restore of each waits in the queue or starts, or
    /// its agent asked for one, which a later pass queues.
    pub async fn restores_underway(&self, id: &SpaceId) -> Result<HashSet<ExecutionId>> {
        let (id, records) = (id.to_owned(), self.records.clone());
        (self.store)
            .read(move |db| {
                let queued = (restores(db)?.into_iter())
                    .filter(|queued| queued.space == id)
                    .map(|queued| queued.execution);
                let requested = requests_queued_in_time(db, &*records, &id)?;
                Ok(queued.chain(requested).collect())
            })
            .await
    }

    /// Queue the restores that stopped agents request once their execution
    /// has ended. A done space's agent waits until `shoal resume` names its
    /// space.
    pub async fn queue_requested_restores(&self) -> Result<()> {
        let records = self.records.clone();
        let requested = (self.store)
            .read(move |db| requested_restores(db, &*records))
            .await?;
        for RequestedRestore {
            space,
            execution,
            env,
        } in requested
        {
            self.queue_requested_restore(space, execution, env).await;
        }
        Ok(())
    }

    /// Queue the restore requested for the agent stopped as `execution` in
    /// `space`, which starts with `env`, and forget the request in the same
    /// transaction. One that cannot be queued stays without holding back the
    /// others.
    async fn queue_requested_restore(
        &self,
        space: Target,
        execution: ExecutionId,
        env: BTreeMap<String, String>,
    ) {
        let queued = self.write_saved(move |tx| {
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

    /// Hand the restores whose waiting wrapper is gone to the daemon, which
    /// starts each agent where its record says it ran. A wrapper is gone once
    /// its execution has ended. A restore whose record is gone is forgotten,
    /// and one whose record cannot be read waits.
    pub async fn adopt_orphaned_restores(&self) -> Result<()> {
        let inherited = self.config.inherited().clone();
        (self.store)
            .write(move |db| {
                for (_, execution) in orphaned_restores(db)? {
                    let record = saved_record(&db.state(), &execution);
                    take_over(db, &execution, record.as_ref(), &inherited)?;
                }
                Ok(())
            })
            .await
    }

    /// Leave the waiting restores the daemon starts of agents load or disk
    /// space stopped mid-turn for `shoal resume` while
    /// `[machine.overload.recovery]` is disabled, as their waiting wrappers
    /// leave theirs, telling each space. Their records stay.
    pub async fn leave_unrecovered_restores(&self, daemon: &dyn Daemon) -> Result<()> {
        if self.config.current().machine.overload.recovery.enabled {
            return Ok(());
        }
        let left = self.load_restores(QueueState::Queued).await?;
        if left.is_empty() {
            return Ok(());
        }
        let ids: Vec<_> = left.iter().map(|restore| restore.id.clone()).collect();
        self.store.write(move |db| delete_waiting(db, &ids)).await?;
        for restore in left {
            self.tell_restore_left(daemon, &restore).await;
        }
        Ok(())
    }

    /// Return the starting restores the daemon starts of agents stopped
    /// mid-turn for load, free disk space or an OOM kill to their place in the
    /// queue as the daemon starts: the healthy readings that admitted them
    /// were the previous daemon's, so they wait for this one's, as a
    /// reattaching wrapper's restore does.
    pub async fn return_recovery_starts(&self) -> Result<()> {
        let starts = self
            .store
            .read(move |db| automatic_restores(db, QueueState::Starting))
            .await?;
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

    /// The restores in `state` the daemon starts of agents load or disk
    /// space stopped mid-turn, which Shoal queued on its own.
    async fn load_restores(&self, state: QueueState) -> Result<Vec<AutomaticRestore>> {
        (self.store)
            .read(move |db| {
                let mut restores = automatic_restores(db, state)?;
                restores.retain(|restore| {
                    let stopped = super::wake::stopped_in(db.state(), &restore.execution);
                    stopped == super::wake::Stopped::ForLoad
                });
                Ok(restores)
            })
            .await
    }

    /// Tell the space of `restore`, which recovery no longer restores, that
    /// its agent stays stopped and what restores it.
    async fn tell_restore_left(&self, daemon: &dyn Daemon, restore: &AutomaticRestore) {
        let space = self.shown_space(&restore.space).await;
        let message = format!(
            "Automatic recovery is disabled, so {} stays stopped; `shoal resume {space}` restores it",
            restore.agent
        );
        let kind = AlertKind::RecoveryBlocked;
        (daemon
            .alerts()
            .notify_space(&restore.name, &restore.space, kind, message))
        .await;
    }

    /// Forget the waiting restores whose stopped agent's record is gone, as
    /// after `shoal restore --now` or `--discard-agent`.
    pub async fn forget_resolved_restores(&self) -> Result<()> {
        self.store
            .write(|db| delete_waiting(db, &resolved_restores(&db.read())?))
            .await
    }

    /// Cancel the restores of `workspace_id`'s stopped agents, requested,
    /// waiting or admitted, for `cause`, and the restarts that would start
    /// one in a new wrapper. Those agents stay stopped until `shoal resume`,
    /// their records naming `cause`. The queue gate keeps dispatch from
    /// queueing a request meanwhile, and a restart from recording its
    /// restore. A restore whose agent already registered has left the queue.
    pub async fn cancel_stopped_restores(
        &self,
        daemon: &dyn Daemon,
        workspace_id: &SpaceId,
        cause: &EndCause,
    ) -> Result<()> {
        let _gate = self.claim_admission().await?;
        self.cancel_renewals(workspace_id).await;
        let id = workspace_id.to_owned();
        let cause = cause.clone();
        (self.write_saved(move |db| {
            let mut follow_ups = crate::follow_ups::FollowUps::default();
            let mut cancelled = Vec::new();
            for (execution, _) in crate::saved_agents::rows::restore_requests(&db.state(), &id) {
                let cleared = crate::saved_agents::rows::clear_restore_request(db, &execution)?;
                follow_ups = follow_ups.and(cleared);
                cancelled.push(execution);
            }
            cancelled.extend(delete_stopped_restores(db, &id)?);
            for execution in &cancelled {
                let named = crate::saved_agents::rows::name_cancellation(db, execution, &cause)?;
                follow_ups = follow_ups.and(named);
            }
            Ok(((), follow_ups))
        }))
        .await?;
        // An agent no longer asleep no longer works its issues.
        daemon.links().settle_agent(workspace_id);
        Ok(())
    }

    /// Name `shoal queue cancel` in the record of the agent whose restore
    /// the removed `entry` started.
    pub(crate) async fn name_cancelled_restore(&self, entry: &QueueEntry) {
        if entry.kind != QueueKind::Restore {
            return;
        }
        let Some(execution) = entry.execution.clone() else {
            return;
        };
        let named = self.write_saved(move |db| {
            let cause = EndCause::RestoreCancelled;
            let follow_ups = crate::saved_agents::rows::name_cancellation(db, &execution, &cause)?;
            Ok(((), follow_ups))
        });
        if let Err(error) = named.await {
            crate::log!("why a restore was cancelled is unsaved: {error:#}");
        }
    }

    /// The workspaces with a stopped agent whose restore is requested or in
    /// the queue, or that a restart starts in a new wrapper. Requires the
    /// queue gate, which keeps restores in the queue, and a restart from
    /// recording its own, until it is released.
    pub async fn pending_restore_workspaces(&self) -> Result<HashSet<SpaceId>> {
        (self.store)
            .read(move |db| {
                let mut pending = restoring_workspaces(db)?;
                pending.extend(crate::restarts::record::renewing_spaces(db.state())?);
                for space in shoal_store::spaces::all_facts(db)? {
                    if !crate::saved_agents::rows::restore_requests(db.state(), &space.id)
                        .is_empty()
                    {
                        pending.insert(space.id);
                    }
                }
                Ok(pending)
            })
            .await
    }

    /// The executions of stopped agents whose restore the daemon starts from
    /// the queue, unlike one a waiting wrapper restores.
    pub async fn queued_stopped_restores(&self) -> Result<HashSet<ExecutionId>> {
        self.store.read(|db| stopped_restores(db)).await
    }

    /// Whether a restore in the queue is about to run the agent of the space
    /// `id` again in a new place: one that starts now, or one that continues
    /// the session a conversion kept for its new place.
    pub async fn restores_moved_agent(&self, id: &SpaceId) -> Result<bool> {
        let space = id.to_owned();
        (self.store)
            .read(move |tx| {
                for (execution, starting) in space_restores(tx, &space)? {
                    if starting || converted(tx.state(), &execution) {
                        return Ok(true);
                    }
                }
                Ok(false)
            })
            .await
    }

    /// Whether the entry `id` restores a stopped agent the daemon starts.
    pub async fn restores_stopped_agent(&self, id: &QueueEntryId) -> Result<bool> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                let started = matches!(super::store::record::get(db, &id)?,
                    Some(StoredQueued::Restore(restore)) if restore.env.is_some());
                Ok(started)
            })
            .await
    }
}

/// The alert for the restore of `agent` whose wrapper exited with `code`
/// before the agent started, naming the wrapper's `error` when it reported
/// one.
/// Queue again the restore of `agent`, stopped as `execution` in `space`,
/// whose wrapper exited after its restore was admitted but before the agent
/// started, as one whose binary an upgrade removed may, in the transaction
/// that records that end. Its saved record gives the environment it starts
/// with under `inherited`. Requires the queue gate.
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

/// What the space hears of the restore of `agent` that failed with exit
/// `code` and the wrapper's `error`, which waits in the agent queue again.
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

#[cfg(test)]
mod tests;
