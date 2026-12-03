//! Restores of stopped agents and last sessions that the daemon starts, rather
//! than a waiting wrapper. `docs/design/queue.md` says what each waits for.
use crate::execution::recovery::LastSessionExt;
use crate::execution::recovery::RecordExt;
use shoal_core::env::Environment;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::{
    queue_entry_ids::QueueEntryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::agent_ends::EndCause;
use shoal_store::Write;
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

use anyhow::{Context as _, Result, ensure};
use rusqlite::{Connection, params};

use super::Start;
use super::store::record::StoredEntry;
use super::store::record::{RestoreEntry, StoredQueued};
use super::store::restores;
use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery;
use crate::model::Asleep;
use crate::model::QueueEntry;
use crate::model::Space;
use crate::paths::Paths;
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
            repository: space.repository_id.as_ref().cloned(),
            name: space.name.to_string(),
        }
    }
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
            state: QueueState::Queued,
        })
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
        restore.target.number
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
        let automatic = restore.automatic();
        super::store::record::update_queued(tx, &queued, |queued| {
            if let StoredQueued::Restore(kept) = queued {
                kept.automatic &= automatic;
            }
        })?;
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
    let automatic = restore.automatic();
    super::store::record::update_queued(db, &id, |queued| {
        if let StoredQueued::Restore(kept) = queued {
            kept.automatic &= automatic;
        }
    })
}

/// The entry of `execution`'s restore, while it is in the queue.
fn record_restore_of(db: &Connection, execution: &ExecutionId) -> Result<Option<QueueEntryId>> {
    super::store::restore_of(db, execution)
}

/// The ready workspaces and the chats whose assignment is not done, where
/// stopped agents restore on their own.
fn open_spaces(db: &Connection) -> Result<Vec<Target>> {
    Ok((shoal_store::spaces::all_facts(db)?.into_iter())
        .filter(|space| space.open() && !space.done)
        .map(|space| Target {
            id: space.id,
            number: space.number,
            repository: space.repository,
            name: space.name,
        })
        .collect())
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

/// The IDs of the `waiting` restores whose recovery record or last session
/// is gone. A file whose existence cannot be read counts as kept.
fn resolved_restores(
    paths: &Paths,
    waiting: Vec<(QueueEntryId, SpaceId, ExecutionId)>,
) -> Vec<QueueEntryId> {
    waiting
        .into_iter()
        .filter(|(_, workspace, execution)| {
            let gone = |path: PathBuf| !path.try_exists().unwrap_or(true);
            gone(recovery::record_path(paths, workspace, execution))
                && gone(recovery::LastSession::path(paths, workspace, execution))
        })
        .map(|(id, _, _)| id)
        .collect()
}

/// Why the agent whose stop saved `record` is asleep, for a restore Shoal
/// queues on its own. A record that names no cause stopped for an unknown
/// one.
fn asleep(record: &recovery::Record) -> Asleep {
    let cause = record.cause.clone().unwrap_or(EndCause::Unknown);
    let between_turns = record.between_turns() || cause == EndCause::Blocked;
    Asleep::new(cause, between_turns)
}

/// The agent stopped as `execution` in `workspace_id`, from its recovery
/// record or else its last session.
fn stopped_agent(
    paths: &Paths,
    workspace_id: &SpaceId,
    execution: &ExecutionId,
) -> Result<Option<crate::agent::Agent>> {
    let record = recovery::Record::load(&recovery::record_path(paths, workspace_id, execution))?;
    if let Some(record) = record {
        return Ok(Some(record.agent));
    }
    let path = recovery::LastSession::path(paths, workspace_id, execution);
    Ok(recovery::LastSession::load(&path)?.map(|last| last.agent))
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
    /// admitted, and return its entry. Queueing it again, or one its waiting
    /// wrapper carries out, keeps its place, and the agent no longer waits
    /// for an update or healthy readings there.
    pub async fn queue_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
    ) -> Result<QueueEntry> {
        self.add_stopped_restore(daemon, workspace, execution, env, false)
            .await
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
        self.add_stopped_restore(daemon, workspace, execution, env, true)
            .await
    }

    /// Queue the restore of the agent stopped as `execution` in `workspace`,
    /// starting it at once when `now`, and return its entry. Asking for it
    /// withdraws the workspace's completion, since the work is not finished.
    /// That waits until the queue's gate is released, since recording a
    /// completion takes that gate under the workspace's item claim.
    async fn add_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
        now: bool,
    ) -> Result<QueueEntry> {
        let space = daemon.spaces().space(space).await?;
        let id = space.id.clone();
        // Read before the restored agent reads its messages.
        daemon.alerts().tell_still_blocked(&id).await;
        let entry = (self.record_stopped_restore(daemon, &space, execution, env, now)).await?;
        daemon.completions().reopen_for_resume(&id).await;
        // The queued agent works its issues again.
        daemon.links().settle_agent(&id);
        Ok(entry)
    }

    /// Record the restore of the agent stopped as `execution` in `space`,
    /// starting it at once when `now`, and return its entry.
    async fn record_stopped_restore(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        execution: &ExecutionId,
        env: BTreeMap<String, String>,
        now: bool,
    ) -> Result<QueueEntry> {
        let agent = stopped_agent(&self.paths, &space.id, execution)?
            .with_context(|| format!("{} has no stopped agent {execution}", space.name))?;
        let restore = Restore::new(Target::of(space), execution, &agent, &env, None)?;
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
    /// agent ran. Requires the queue gate.
    pub async fn admit_stopped_restore(
        &self,
        space: &Space,
        execution: &ExecutionId,
        id: QueueEntryId,
    ) -> Result<Start> {
        let path = recovery::record_path(&self.paths, &space.id, execution);
        let record = recovery::Record::load(&path)?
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
        self.store.write(move |tx| insert(tx, &restore)).await?;
        Ok(start)
    }

    /// Queue the restore of `agent`, stopped as `execution` in `workspace`,
    /// whose wrapper exited after its restore was admitted but before the agent
    /// started, as one whose binary an upgrade removed may, telling the space
    /// its exit `code` and the wrapper's `error`. Returns whether it is
    /// queued; otherwise its record stays for `shoal resume`.
    pub async fn queue_failed_restore(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        agent: &crate::agent::Agent,
        execution: &ExecutionId,
        code: i32,
        error: Option<&str>,
    ) -> bool {
        let path = recovery::record_path(&self.paths, &space.id, execution);
        let Some(record) = recovery::Record::load(&path).ok().flatten() else {
            return false;
        };
        let env = crate::terminal::detached_start_environment(
            record.origin.as_ref(),
            self.config.inherited(),
        );
        let queued = async {
            // Healthy readings admitted the restore that failed.
            recovery::clear_load_mark(&self.paths, &space.id, execution)?;
            let restore = Restore::new(
                Target::of(space),
                execution,
                agent,
                &env,
                Some(asleep(&record)),
            )?;
            let _gate = self.claim_admission().await?;
            self.store.write(move |tx| insert(tx, &restore)).await
        };
        if let Err(error) = queued.await {
            crate::log!("agent queue: cannot queue failed restore of {execution}: {error:#}");
            return false;
        }
        daemon
            .alerts()
            .notify_space(
                &space.name,
                &space.id,
                shoal_daemon_base::alerts::AlertKind::AgentExited,
                failed_restore_message(agent, code, error),
            )
            .await;
        true
    }

    /// Queue the restores that stopped agents request once their execution
    /// has ended. A done space's agent waits until `shoal resume` names its
    /// space.
    pub async fn queue_requested_restores(&self) -> Result<()> {
        let (spaces, recorded) = self
            .store
            .read(move |db| Ok((open_spaces(db)?, recorded_executions(db)?)))
            .await?;
        for space in spaces {
            for (execution, env) in recovery::restore_requests(&self.paths, &space.id)? {
                if !recorded.contains(&execution) {
                    self.queue_requested_restore(&space, &execution, &env)
                        .await?;
                }
            }
        }
        Ok(())
    }

    /// Queue the restore requested for the agent stopped as `execution` in
    /// `space`, which starts with `env`, then forget the request. One whose
    /// record is gone, resumed or forgotten, is only forgotten; one that
    /// cannot be queued stays without holding back the others.
    async fn queue_requested_restore(
        &self,
        space: &Target,
        execution: &ExecutionId,
        env: &BTreeMap<String, String>,
    ) -> Result<()> {
        let path = recovery::record_path(&self.paths, &space.id, execution);
        if let Some(record) = recovery::Record::load(&path).ok().flatten() {
            let asleep = Some(asleep(&record));
            let restore = Restore::new(space.clone(), execution, &record.agent, env, asleep)?;
            let queued = (self.store).write(move |tx| insert(tx, &restore));
            if let Err(error) = queued.await {
                crate::log!("agent queue: cannot queue restore of {execution}: {error:#}");
                return Ok(());
            }
        }
        recovery::forget_restore_request(&self.paths, &space.id, execution)
    }

    /// Hand the restores whose waiting wrapper is gone to the daemon, which
    /// starts each agent where its record says it ran. A wrapper is gone once
    /// its execution has ended. A restore whose record is gone is forgotten,
    /// and one whose record cannot be read waits.
    pub async fn adopt_orphaned_restores(&self) -> Result<()> {
        let orphaned = self.store.read(orphaned_restores).await?;
        for (space, execution) in orphaned {
            let path = recovery::record_path(&self.paths, &space, &execution);
            let Ok(record) = recovery::Record::load(&path) else {
                continue;
            };
            let inherited = self.config.inherited().clone();
            (self.store)
                .write(move |db| take_over(db, &execution, record.as_ref(), &inherited))
                .await?;
        }
        Ok(())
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
        let restores = self
            .store
            .read(move |db| automatic_restores(db, state))
            .await?;
        Ok((restores.into_iter())
            .filter(|restore| {
                self.stopped_as(&restore.space, &restore.execution) == super::wake::Stopped::ForLoad
            })
            .collect())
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
        let waiting = self.store.read(waiting_restores).await?;
        let resolved = resolved_restores(&self.paths, waiting);
        if resolved.is_empty() {
            return Ok(());
        }
        self.store
            .write(move |db| delete_waiting(db, &resolved))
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
        let mut cancelled = self.clear_restore_requests(workspace_id)?;
        let id = workspace_id.to_owned();
        cancelled.extend(
            (self.store)
                .write(move |db| delete_stopped_restores(db, &id))
                .await?,
        );
        self.name_cancellation(workspace_id, &cancelled, cause)
            .await;
        // An agent no longer asleep no longer works its issues.
        daemon.links().settle_agent(workspace_id);
        Ok(())
    }

    /// Forget the restore requests of `workspace_id`'s stopped agents,
    /// returning their executions.
    fn clear_restore_requests(&self, workspace_id: &SpaceId) -> Result<Vec<ExecutionId>> {
        let requested = recovery::restore_requests(&self.paths, workspace_id)?;
        for (execution, _) in &requested {
            recovery::forget_restore_request(&self.paths, workspace_id, execution)?;
        }
        Ok(requested
            .into_iter()
            .map(|(execution, _)| execution)
            .collect())
    }

    /// Name `shoal queue cancel` in the record of the agent whose restore
    /// the removed `entry` started.
    pub(crate) async fn name_cancelled_restore(&self, entry: &QueueEntry) {
        if entry.kind != QueueKind::Restore {
            return;
        }
        if let (Some(space), Some(execution)) = (entry.space(), &entry.execution) {
            let cancelled = std::slice::from_ref(execution);
            (self.name_cancellation(space, cancelled, &EndCause::RestoreCancelled)).await;
        }
    }

    /// Name `cause` in the records of the agents of `workspace_id` stopped
    /// as `cancelled`, whose restores it cancelled, and record them anew.
    async fn name_cancellation(
        &self,
        workspace_id: &SpaceId,
        cancelled: &[ExecutionId],
        cause: &EndCause,
    ) {
        if cancelled.is_empty() {
            return;
        }
        for execution in cancelled {
            if let Err(error) =
                recovery::save_cancellation(&self.paths, workspace_id, execution, cause)
            {
                crate::log!("why the restore of {execution} was cancelled is unsaved: {error:#}");
            }
        }
        self.record_saved(workspace_id).await;
    }

    /// The workspaces with a stopped agent whose restore is requested or in
    /// the queue, or that a restart starts in a new wrapper. Requires the
    /// queue gate, which keeps restores in the queue, and a restart from
    /// recording its own, until it is released.
    pub async fn pending_restore_workspaces(&self) -> Result<HashSet<SpaceId>> {
        let (spaces, queued) = self
            .store
            .read(move |db| {
                let spaces = shoal_store::spaces::all_facts(db)?
                    .into_iter()
                    .map(|space| space.id);
                Ok((spaces.collect::<Vec<_>>(), restoring_workspaces(db)?))
            })
            .await?;
        let mut pending = queued;
        pending.extend(self.renewing_workspaces().await);
        for space in spaces {
            if !recovery::restore_requests(&self.paths, &space)?.is_empty() {
                pending.insert(space);
            }
        }
        Ok(pending)
    }

    /// The executions of stopped agents whose restore the daemon starts from
    /// the queue, unlike one a waiting wrapper restores.
    pub async fn queued_stopped_restores(&self) -> Result<HashSet<ExecutionId>> {
        self.store.read(stopped_restores).await
    }

    /// Whether a restore in the queue is about to run the agent of the space
    /// `id` again in a new place: one that starts now, or one that continues
    /// the session a conversion kept for its new place.
    pub async fn restores_moved_agent(&self, id: &SpaceId) -> Result<bool> {
        let space = id.to_owned();
        let restores = self
            .store
            .read(move |tx| space_restores(tx, &space))
            .await?;
        Ok((restores.iter())
            .any(|(execution, starting)| *starting || self.converted(id, execution)))
    }

    /// Whether the last session `execution` of the space `id` kept is one a
    /// conversion kept, to continue in the space's new place.
    fn converted(&self, id: &SpaceId, execution: &ExecutionId) -> bool {
        let path = recovery::LastSession::path(&self.paths, id, execution);
        recovery::LastSession::load(&path)
            .ok()
            .flatten()
            .is_some_and(|last| last.converted)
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
fn failed_restore_message(agent: &crate::agent::Agent, code: i32, error: Option<&str>) -> String {
    let error = error.map(|error| format!(": {error}")).unwrap_or_default();
    format!(
        "Restore of {agent} failed with exit code {code}{error}; its restore waits in the agent queue"
    )
}

#[cfg(test)]
mod tests;
