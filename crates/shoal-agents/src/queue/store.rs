//! The queue's rows.
use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::among::Among;
use shoal_store::transitions::Transition;
use shoal_store::{Read, Write};

pub mod plans;
pub mod record;
#[cfg(any(test, feature = "test-support"))]
pub mod seeds;

pub use plans::{Planned, PlannedFields, PlannedItem, StoredSource};
use record::{JOINED, LaunchEntry, RestoreEntry, StoredEntry, StoredQueued};

use super::blockers;
use crate::daemon::{Records, Removals};
use crate::model::QueueEntry;
use crate::model::{QueueRequest, QueuedJob, QueuedStart};
use crate::state::QueueState;
use crate::state::{BlockerKind, QueueKind};
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::space_state::{PendingStart, StartKind};
use shoal_protocol::time::UnixTime;

shoal_store::lifecycle! {
    /// Where an entry of the queue stands. A launch whose start failed
    /// leaves the queue for its space's failed launch, so the column never
    /// holds `failed`.
    pub QueueLifecycle(QueueState) in agent_queue.state by id: QueueEntryId {
        Queued => Starting;
        Starting => Queued;
    }
}

/// Run `delete`, a `DELETE FROM agent_queue` that returns each deleted
/// entry's `execution_id`, and drop the undelivered retries of the ended
/// executions whose restores it deleted. Returns how many it deleted.
pub(crate) fn delete_entries(
    tx: &Write<'_>,
    delete: &str,
    params: impl rusqlite::Params,
) -> Result<usize> {
    let restored = tx
        .prepare(delete)?
        .query_map(params, |row| row.get::<_, Option<ExecutionId>>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for execution in restored.iter().flatten() {
        crate::turn_retry::store::restore_ended(tx, execution)?;
    }
    Ok(restored.len())
}

/// A waiting row of the queue.
pub struct QueuedRow {
    pub id: QueueEntryId,
    /// The repository of the space it starts in; none for a chat without
    /// one.
    pub repository: Option<RepositoryId>,
    pub kind: QueueKind,
    pub execution: Option<ExecutionId>,
    pub workspace: Option<SpaceId>,
    /// Whether the daemon starts it, rather than a waiting wrapper.
    pub started_here: bool,
    /// Whether Shoal queued the restore on its own.
    pub automatic: bool,
    /// A job's entry's job.
    pub job: Option<QueuedJob>,
    /// The mode a launch's agent starts in.
    pub mode: Option<crate::config::modes::ModeName>,
    /// The agent it starts.
    pub agent: shoal_protocol::agent::Agent,
    /// The model a launch asks for over the configured one.
    pub model: Option<String>,
    /// Whether a recorded move takes its space, which holds it until the
    /// move ends.
    pub moving: bool,
    /// Whether it waits for a blocker besides its own setup, such as other
    /// work, and so for no room until then.
    pub blocked: bool,
    /// Whether its start asked to start it at once once its setup lets it.
    pub at_once: bool,
    /// When it joined the queue.
    pub queued_at: UnixTime,
}

/// The waiting rows of the queue, in order.
/// Its rows and the spaces a move takes show one commit, so a row's
/// `moving` holds for the row it read.
pub fn queued_rows(
    db: &shoal_store::Read<'_>,
    records: &dyn crate::daemon::Records,
) -> Result<Vec<QueuedRow>> {
    let moving = records.spaces().moving_spaces(db.state());
    Ok(db
        .prepare(&format!(
            "SELECT q.id,q.repository_id,q.kind,q.execution_id,q.space_id,q.job,q.handle,
                    e.record,
                    EXISTS (SELECT 1 FROM agent_queue_blockers b
                        WHERE b.entry_id=q.id AND b.kind!=?2) AS blocked
                 FROM {JOINED} WHERE q.state=?1 ORDER BY q.seq"
        ))?
        .query_map(params![QueueState::Queued, BlockerKind::Setup], |row| {
            let queued = record::queued(row)?;
            Ok(QueuedRow {
                id: row.get("id")?,
                repository: row.get("repository_id")?,
                kind: row.get("kind")?,
                execution: row.get("execution_id")?,
                workspace: row.get("space_id")?,
                started_here: queued.env().is_some(),
                automatic: queued.automatic(),
                job: shoal_store::jobs::queued_job(row)?,
                mode: queued.entry().mode.clone(),
                agent: queued.entry().agent.clone(),
                model: queued.requested_model().map(str::to_owned),
                moving: (row.get::<_, Option<SpaceId>>("space_id")?)
                    .is_some_and(|space| moving.contains(&space)),
                blocked: row.get("blocked")?,
                at_once: queued.entry().starts_at_once,
                queued_at: queued.entry().created_at,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The start the queued launch `row` plans, whose column `record` keeps it.
pub fn queued_start(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueuedStart> {
    let index = row.as_ref().column_index("record")?;
    let failed = |error: anyhow::Error| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    };
    let StoredQueued::Launch(launch) = record::queued(row)? else {
        return Err(failed(anyhow::anyhow!("the queue entry is no launch")));
    };
    launch.planned().start().map_err(failed)
}

/// A launch in the queue, with its record.
struct QueuedLaunchRecord {
    id: QueueEntryId,
    repository: Option<RepositoryId>,
    state: QueueState,
    launch: LaunchEntry,
}

/// Each queued launch's record, waiting or starting, in the queue's order.
fn launches(db: &rusqlite::Connection) -> Result<Vec<QueuedLaunchRecord>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT q.id,q.repository_id,q.state,e.record FROM {JOINED} WHERE q.kind=?1 ORDER BY q.seq"
    ))?;
    let rows = statement.query_map([QueueKind::Launch], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, record::queued(row)?))
    })?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((rows.into_iter())
        .filter_map(|(id, repository, state, queued)| match queued {
            StoredQueued::Launch(launch) => Some(QueuedLaunchRecord {
                id,
                repository,
                state,
                launch: *launch,
            }),
            StoredQueued::Restore(_) | StoredQueued::Job(_) => None,
        })
        .collect())
}

/// The issues the queue's launches start on, waiting or starting.
pub fn queued_issues(db: &rusqlite::Connection) -> Result<HashSet<ItemRef>> {
    Ok((launches(db)?.into_iter())
        .filter_map(|queued| queued.launch.plan.issue().cloned())
        .collect())
}

/// The issue and the PR that each of the queue's launches starts on, by
/// its entry.
pub fn queued_items(db: &rusqlite::Connection) -> Result<Vec<(QueueEntryId, PlannedItem)>> {
    Ok((launches(db)?.into_iter())
        .flat_map(|QueuedLaunchRecord { id, launch, .. }| {
            (launch.plan.items().into_iter()).map(move |item| (id.clone(), item))
        })
        .collect())
}

/// A waiting launch in a repository, with the labels of its issue as it
/// was queued with them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelledLaunch {
    pub id: QueueEntryId,
    pub repository: RepositoryId,
    pub labels: Vec<String>,
}

/// A restore in the queue, with its record.
pub struct QueuedRestore {
    pub id: QueueEntryId,
    pub space: SpaceId,
    pub execution: ExecutionId,
    pub state: QueueState,
    pub restore: RestoreEntry,
}

/// Each restore in the queue, waiting or starting, in the queue's order.
pub fn restores(db: &rusqlite::Connection) -> Result<Vec<QueuedRestore>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT q.id,q.space_id,q.execution_id,q.state,e.record FROM {JOINED}
         WHERE q.kind=?1 ORDER BY q.seq"
    ))?;
    let rows = statement.query_map([QueueKind::Restore], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            record::queued(row)?,
        ))
    })?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((rows.into_iter())
        .filter_map(|(id, space, execution, state, queued)| match queued {
            StoredQueued::Restore(restore) => Some(QueuedRestore {
                id,
                space,
                execution,
                state,
                restore,
            }),
            StoredQueued::Launch(_) | StoredQueued::Job(_) => None,
        })
        .collect())
}

/// The restores that wait in the queue or start now, each with its space
/// and the execution it restores, none where the entry names none.
pub fn restoring(db: &rusqlite::Connection) -> Result<Vec<(SpaceId, Option<ExecutionId>)>> {
    let mut statement = db.prepare(
        "SELECT space_id, execution_id FROM agent_queue
         WHERE kind=?1 AND state IN (?2,?3) AND space_id IS NOT NULL ORDER BY seq",
    )?;
    let rows = statement.query_map(
        params![QueueKind::Restore, QueueState::Queued, QueueState::Starting],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The waiting launches in a repository that were queued with their
/// issue's labels, in order.
pub fn labelled_launches(db: &rusqlite::Connection) -> Result<Vec<LabelledLaunch>> {
    Ok((launches(db)?.into_iter())
        .filter(|queued| queued.state == QueueState::Queued)
        .filter_map(|queued| {
            Some(LabelledLaunch {
                id: queued.id,
                repository: queued.repository?,
                labels: queued.launch.issue_labels,
            })
        })
        .collect())
}

/// A launch to record in the queue.
pub struct Launch {
    pub id: QueueEntryId,
    /// The repository of the space it starts in; none for a chat without
    /// one.
    pub repository: Option<RepositoryId>,
    pub request: LaunchRequest,
    pub state: QueueState,
    /// The recorded space the launch starts its agent in; none for a chat's
    /// its caller records once admitted.
    pub space: Option<SpaceId>,
    /// The space whose scoped process queued a chat's launch, in whose
    /// scope the launch records the chat.
    pub scope: Option<SpaceId>,
    /// What a launch in a workspace waits for there.
    pub awaits: Awaits,
}

/// What a launch in a workspace waits for before it may start.
#[derive(Debug, Clone, Copy, Default)]
pub enum Awaits {
    /// A retried setup, when the workspace's setup failed or never started.
    #[default]
    FailedSetup,
    /// The preparation of the new workspace a start opened, past its
    /// post-setup hook, whatever state the workspace is in, then starting
    /// at once regardless of the limits when `at_once`.
    Preparation { at_once: bool },
}

/// What a launch asks for, a workspace's or a chat's, as its row records it.
pub struct LaunchRequest {
    pub name: shoal_protocol::space_names::SpaceName,
    pub start: QueuedStart,
    pub env: std::collections::BTreeMap<String, String>,
    pub blockers: Vec<shoal_protocol::progress::Blocker>,
    pub priority: Option<shoal_protocol::priority::Priority>,
}

impl From<QueueRequest> for LaunchRequest {
    fn from(request: QueueRequest) -> Self {
        Self {
            name: request.name,
            start: request.start,
            env: request.env,
            blockers: request.blockers,
            priority: None,
        }
    }
}

/// End the starting launches that created or opened `workspace` whose setup
/// failed, freeing their slots, whether or not their caller is still there to
/// end them. The launch left waiting for its setup takes their place.
fn end_failed_starts(tx: &Write<'_>, workspace: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM agent_queue WHERE space_id=?1 AND kind=?2 AND state=?3",
        params![workspace, QueueKind::Launch, QueueState::Starting],
    )?;
    Ok(())
}

/// Whether an agent of `workspace`'s own waits in the queue or starts there.
/// The starting launches whose setup failed there do not count, since the
/// launch left waiting for that setup takes their place. Nor does an asleep
/// agent's waiting restore, which counts as its stopped agent.
pub fn queues_agent_in(tx: &Connection, workspace: &SpaceId) -> Result<bool> {
    let failed_setup = setup_failed(tx, workspace)?;
    Ok(
        (agent_starts_in(tx, workspace)?.into_iter()).any(|(state, queued)| match &queued {
            StoredQueued::Launch(_) => !(failed_setup && state == QueueState::Starting),
            StoredQueued::Restore(_) => !(queued.automatic() && state == QueueState::Queued),
            StoredQueued::Job(_) => false,
        }),
    )
}

/// Each launch and restore queued in `workspace`, with its state, waiting
/// or starting.
fn agent_starts_in(
    db: &Connection,
    workspace: &SpaceId,
) -> Result<Vec<(QueueState, StoredQueued)>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT q.state,e.record FROM {JOINED} WHERE q.space_id=?1 AND q.kind IN (?2,?3)
         ORDER BY q.seq"
    ))?;
    let rows = statement.query_map(
        params![workspace, QueueKind::Launch, QueueKind::Restore],
        |row| Ok((row.get(0)?, record::queued(row)?)),
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The restores of an asleep agent of `workspace`, which Shoal queued on
/// its own, that wait in the queue.
pub fn asleep_restores(tx: &Connection, workspace: &SpaceId) -> Result<Vec<QueueEntryId>> {
    let mut statement = tx.prepare_cached(&format!(
        "SELECT q.id,e.record FROM {JOINED} WHERE q.space_id=?1 AND q.kind=?2 AND q.state=?3
         ORDER BY q.seq"
    ))?;
    let rows = statement.query_map(
        params![workspace, QueueKind::Restore, QueueState::Queued],
        |row| Ok((row.get(0)?, record::queued(row)?)),
    )?;
    let rows = rows.collect::<rusqlite::Result<Vec<(QueueEntryId, StoredQueued)>>>()?;
    Ok((rows.into_iter())
        .filter(|(_, queued)| queued.automatic())
        .map(|(id, _)| id)
        .collect())
}

/// Whether a launch waits in the queue or starts in `workspace`, holding
/// its one agent.
pub fn queues_launch_in(tx: &Connection, workspace: &SpaceId) -> Result<bool> {
    shoal_store::exists(
        tx,
        "SELECT 1 FROM agent_queue WHERE space_id=?1 AND kind=?2",
        params![workspace, QueueKind::Launch],
    )
}

/// Whether a launch or a restore of the space `id`'s agent waits or starts
/// in the queue.
pub fn queues_agent_of(db: &rusqlite::Connection, id: &SpaceId) -> Result<bool> {
    shoal_store::exists(
        db,
        "SELECT 1 FROM agent_queue WHERE kind IN (?2,?3) AND space_id=?1",
        params![id, QueueKind::Launch, QueueKind::Restore],
    )
}

/// Whether the queue holds an entry of `repository`, waiting or starting.
pub fn queues_in(db: &rusqlite::Connection, repository: &RepositoryId) -> Result<bool> {
    shoal_store::exists(
        db,
        "SELECT 1 FROM agent_queue WHERE repository_id=?1",
        [repository],
    )
}

/// Whether the queue holds an entry of `repository` besides its waiting
/// CI jobs, which hold nothing in its directory yet.
pub fn queues_work_in(db: &rusqlite::Connection, repository: &RepositoryId) -> Result<bool> {
    shoal_store::exists(
        db,
        "SELECT 1 FROM agent_queue WHERE repository_id=?1 AND NOT (kind=?2 AND state=?3)",
        params![repository, QueueKind::Job, QueueState::Queued],
    )
}

/// Whether a queued launch waits to start its agent in `workspace`.
pub fn launch_waits_to_open(db: &rusqlite::Connection, workspace: &SpaceId) -> Result<bool> {
    shoal_store::exists(
        db,
        "SELECT 1 FROM agent_queue WHERE space_id=?1 AND kind=?2 AND state=?3",
        params![workspace, QueueKind::Launch, QueueState::Queued],
    )
}

/// The waiting launches that wait for no more than admission and their
/// space's preparation, with the space each starts its agent in.
const WAITING_LAUNCHES: &str = "SELECT q.space_id, e.record FROM agent_queue q
    JOIN queue_entries e ON e.entry_id=q.id
    WHERE q.space_id IS NOT NULL AND q.kind=?1 AND q.state=?2
    AND NOT EXISTS (SELECT 1 FROM agent_queue_blockers b WHERE b.entry_id=q.id AND b.kind!=?3)";

/// The start each waiting launch another machine could queue plans, by the
/// space it starts its agent in: one that waits for no more than admission
/// and its space's preparation, and that [`carries_elsewhere`].
pub fn carried_launches(db: &rusqlite::Connection) -> Result<HashMap<SpaceId, QueuedStart>> {
    let mut statement = db.prepare(WAITING_LAUNCHES)?;
    let rows = statement.query_map(
        params![QueueKind::Launch, QueueState::Queued, BlockerKind::Setup],
        |row| Ok((row.get::<_, SpaceId>("space_id")?, queued_start(row)?)),
    )?;
    let mut launches = HashMap::new();
    for row in rows {
        let (space, start) = row?;
        if carries_elsewhere(&start) {
            launches.insert(space, start);
        }
    }
    Ok(launches)
}

/// The launch waiting in the queue to start the agent of `space`, with its
/// priority and what it waits for besides its space's preparation.
pub fn waiting_launch(
    db: &rusqlite::Connection,
    space: &SpaceId,
) -> Result<Option<super::kept_launches::Waiting>> {
    let found = db
        .query_row(
            "SELECT q.id, e.record FROM agent_queue q JOIN queue_entries e ON e.entry_id=q.id
             WHERE q.space_id=?1 AND q.kind=?2 AND q.state=?3",
            params![space, QueueKind::Launch, QueueState::Queued],
            |row| {
                let priority = record::queued(row)?.priority();
                Ok((
                    row.get::<_, QueueEntryId>("id")?,
                    queued_start(row)?,
                    priority,
                ))
            },
        )
        .optional()?;
    let Some((entry, start, priority)) = found else {
        return Ok(None);
    };
    Ok(Some(super::kept_launches::Waiting {
        start,
        blockers: waited_for(db, &entry)?,
        priority,
    }))
}

/// The blockers of the waiting launch `entry` besides its space's
/// preparation, in the order they were recorded.
fn waited_for(
    db: &rusqlite::Connection,
    entry: &QueueEntryId,
) -> Result<Vec<super::kept_launches::Waited>> {
    Ok(db
        .prepare(
            "SELECT kind,target FROM agent_queue_blockers WHERE entry_id=?1 AND kind!=?2
             ORDER BY rowid",
        )?
        .query_map(params![entry, BlockerKind::Setup], |row| {
            Ok(super::kept_launches::Waited {
                kind: row.get(0)?,
                target: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The spaces whose launch waits in the queue though another machine
/// could not queue it as it is, which [`carried_launches`] leaves out.
pub fn uncarried_launches(db: &rusqlite::Connection) -> Result<HashSet<SpaceId>> {
    let carried = carried_launches(db)?;
    let waiting: HashSet<SpaceId> = db
        .prepare(
            "SELECT space_id FROM agent_queue WHERE space_id IS NOT NULL AND kind=?1 AND state=?2",
        )?
        .query_map(params![QueueKind::Launch, QueueState::Queued], |row| {
            row.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok((waiting.into_iter())
        .filter(|space| !carried.contains_key(space))
        .collect())
}

/// The spaces whose agent's launch the queue starts now.
pub fn starting_launches(db: &rusqlite::Connection) -> Result<HashSet<SpaceId>> {
    Ok(db
        .prepare(
            "SELECT space_id FROM agent_queue WHERE space_id IS NOT NULL AND kind=?1 AND state=?2",
        )?
        .query_map(params![QueueKind::Launch, QueueState::Starting], |row| {
            row.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Whether another machine can queue `start` as it is: the daemon starts
/// it, not a caller's terminal here, and from no session of this machine's.
pub fn carries_elsewhere(start: &QueuedStart) -> bool {
    !start.launch.here && start.launch.fork.is_none()
}

/// The first start of the agent of each space `among` covers that waits in
/// the queue or starts, or else its failed launch.
pub fn pending_starts(
    db: &rusqlite::Connection,
    among: &Among,
) -> Result<HashMap<SpaceId, PendingStart>> {
    let failed = PendingStart {
        kind: StartKind::Launch,
        state: QueueState::Failed,
    };
    let mut pending: HashMap<SpaceId, PendingStart> = (failed_launches(db, among)?.into_iter())
        .map(|space| (space, failed))
        .collect();
    let sql = format!(
        "SELECT space_id,kind,state FROM agent_queue WHERE kind IN (?2,?3) AND {}
            ORDER BY seq DESC",
        Among::condition("space_id")
    );
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map(
        params![among, StartKind::Launch, StartKind::Restore],
        |row| {
            let start = PendingStart {
                kind: row.get(1)?,
                state: row.get(2)?,
            };
            Ok((row.get::<_, SpaceId>(0)?, start))
        },
    )?;
    // Newest first, so the first start of each space is the last it keeps.
    for row in rows {
        let (space, start) = row?;
        pending.insert(space, start);
    }
    Ok(pending)
}

/// The spaces `among` covers whose launch failed.
fn failed_launches(db: &rusqlite::Connection, among: &Among) -> Result<HashSet<SpaceId>> {
    let sql = format!(
        "SELECT space_id FROM failed_launches WHERE {}",
        Among::condition("space_id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Whether an agent launch in the space `id`, or one of a chat its scoped
/// process queued that has not recorded the chat, waits in the queue or
/// starts.
pub fn has_queued_launch(db: &rusqlite::Connection, id: &SpaceId) -> Result<bool> {
    Ok(queued_launches(db, &Among::new([id]))?.contains(id))
}

/// The spaces `among` covers for which [`has_queued_launch`] holds.
pub fn queued_launches(db: &rusqlite::Connection, among: &Among) -> Result<HashSet<SpaceId>> {
    let sql = format!(
        "SELECT COALESCE(space_id,scope_space_id) FROM agent_queue WHERE kind=?2
            AND ({} OR (space_id IS NULL AND {}))",
        Among::condition("space_id"),
        Among::condition("scope_space_id"),
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map(params![among, QueueKind::Launch], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The agent the newest queue entry of the space `id` starts.
pub fn queued_agent(
    db: &rusqlite::Connection,
    id: &SpaceId,
) -> Result<Option<crate::agent::Agent>> {
    let newest = db
        .query_row(
            "SELECT (SELECT record FROM queue_entries WHERE entry_id=agent_queue.id) AS record FROM agent_queue WHERE space_id=?1 ORDER BY rowid DESC LIMIT 1",
            [id],
            record::of,
        )
        .optional()?;
    Ok(newest.map(|record| record.agent))
}

/// Whether `workspace`'s setup failed, or never started and runs in no
/// execution, as when the daemon refused it, either of which a retried
/// setup can ready.
fn setup_failed(tx: &Connection, workspace: &SpaceId) -> Result<bool> {
    use crate::state::WorkspaceState;
    let state = shoal_store::spaces::facts(tx, workspace)?.and_then(|space| space.state);
    Ok(match state {
        Some(WorkspaceState::Failed) => true,
        Some(WorkspaceState::Preparing) => !shoal_store::exists(
            tx,
            "SELECT 1 FROM executions WHERE space_id=?1",
            [workspace],
        )?,
        _ => false,
    })
}

/// Record `launch` once [`ensure_recordable`] lets it: it takes the place
/// of the start whose setup failed in a workspace it waits in, and of its
/// space's failed launch.
pub fn insert_launch(
    tx: &Write<'_>,
    records: &dyn Records,
    removals: &dyn Removals,
    launch: &Launch,
) -> Result<()> {
    let waits_for_setup = ensure_recordable(&tx.read(), removals, launch)?;
    let workspace = launch_workspace(tx, launch)?;
    if let (Some(workspace), Awaits::FailedSetup) = (workspace, launch.awaits)
        && waits_for_setup
    {
        end_failed_starts(tx, workspace)?;
    }
    let at_once = matches!(launch.awaits, Awaits::Preparation { at_once: true });
    if let Some(space) = &launch.space {
        super::failures::replace(tx, space)?;
    }
    let request = &launch.request;
    let Planned {
        fields,
        plan,
        narrowing,
        issue_labels,
        source,
    } = Planned::of(&request.start);
    let now = UnixTime::now();
    let entry = StoredEntry {
        mode: fields.mode,
        issue_title: fields.issue_title,
        seen_at: (launch.state == QueueState::Starting).then_some(now),
        starts_at_once: at_once,
        ..StoredEntry::new(request.name.clone(), fields.agent, now)
    };
    tx.execute(
        "INSERT INTO agent_queue(id,kind,repository_id,state,space_id,scope_space_id)
         VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            launch.id,
            QueueKind::Launch,
            launch.repository,
            launch.state,
            launch.space,
            launch.scope,
        ],
    )?;
    let queued = StoredQueued::Launch(Box::new(LaunchEntry {
        entry,
        plan,
        env: request.env.clone(),
        narrowing,
        issue_labels,
        source,
        priority: request.priority,
    }));
    record::put(tx, &launch.id, &queued)?;
    let repository = launch.repository.as_ref();
    blockers::record(tx, records, &launch.id, repository, &request.blockers)?;
    if let Some(workspace) = workspace
        && waits_for_setup
    {
        blockers::wait_for_setup(tx, &launch.id, workspace)?;
    }
    Ok(())
}

/// The space `launch` starts its agent in when that space has a worktree,
/// whose setup the launch may wait for.
fn launch_workspace<'a>(
    db: &rusqlite::Connection,
    launch: &'a Launch,
) -> Result<Option<&'a SpaceId>> {
    Ok(match &launch.space {
        Some(space) if shoal_store::spaces::is_workspace(db, space)? => Some(space),
        _ => None,
    })
}

/// Refuse `launch` while its repository queues another launch in the same
/// workspace or is being removed, and once the space it names is gone.
/// Names repeat, so they tell no two launches apart. A launch in a workspace needs it ready in the same transaction, or
/// failed in its setup for one that waits its turn. A launch a space queued
/// needs that space present and not being removed: removal reserves the space
/// before its final checks, so the launch either precedes them, which keeps the
/// space, or is refused here. Returns whether it waits for the workspace's
/// setup.
pub fn ensure_recordable(tx: &Read<'_>, removals: &dyn Removals, launch: &Launch) -> Result<bool> {
    if let Some(repository) = &launch.repository {
        ensure!(
            !shoal_store::repository_removing(tx.state(), repository),
            "the repository is being removed"
        );
    }
    if let Some(space) = &launch.space {
        ensure!(
            shoal_store::exists(tx, "SELECT 1 FROM spaces WHERE id=?1", [space])?,
            "space {space} was removed"
        );
    }
    let workspace = launch_workspace(tx, launch)?;
    let waits_for_setup = match (workspace, launch.awaits) {
        (Some(_), Awaits::Preparation { .. }) => true,
        (Some(workspace), Awaits::FailedSetup) => {
            !launch.request.start.launch.now && setup_failed(tx, workspace)?
        }
        (None, _) => false,
    };
    if let (Some(workspace), Awaits::FailedSetup) = (workspace, launch.awaits)
        && !waits_for_setup
    {
        shoal_store::require_ready(tx, workspace).context("start agents in a ready workspace")?;
    }
    if let Some(space) = &launch.scope {
        (removals.require_taking_work(tx, space))
            .context("the space that queued the launch is being removed")?;
    }
    if let Some(chat) = launch.space.as_ref().filter(|_| workspace.is_none()) {
        ensure!(
            !queues_launch_in(tx, chat)?,
            "chat {chat} has an agent waiting in the agent queue"
        );
    }
    // The starts whose setup failed give way to a launch that waits there.
    let replaces_failed_starts = waits_for_setup && matches!(launch.awaits, Awaits::FailedSetup);
    ensure!(
        !shoal_store::exists(
            tx,
            "SELECT 1 FROM agent_queue WHERE repository_id=?1 AND kind=?2
                AND space_id=?3 AND NOT (?4 AND state=?5)",
            params![
                launch.repository,
                QueueKind::Launch,
                workspace,
                replaces_failed_starts,
                QueueState::Starting
            ],
        )?,
        "{} is already in the agent queue",
        launch.request.name
    );
    Ok(waits_for_setup)
}

/// Record a launch `id`, waiting to open `workspace`, that keeps what
/// [`insert_launch`] recorded for the launch `from`.
pub fn copy_launch_waiting(
    tx: &Write<'_>,
    from: &QueueEntryId,
    id: &QueueEntryId,
    workspace: &SpaceId,
) -> Result<()> {
    let Some(mut copied) = record::get(tx, from)? else {
        return Ok(());
    };
    let entry = copied.entry_mut();
    entry.seen_at = None;
    entry.starts_at_once = false;
    tx.execute(
        "INSERT INTO agent_queue(id,kind,repository_id,state,space_id,scope_space_id)
         SELECT ?2,kind,repository_id,?3,?4,scope_space_id FROM agent_queue WHERE id=?1",
        params![from, id, QueueState::Queued, workspace],
    )?;
    record::put(tx, id, &copied)?;
    Ok(())
}

/// The restore of a stopped agent whose wrapper waits for it.
pub struct WaitingRestore {
    pub space: crate::model::Space,
    pub execution: ExecutionId,
    pub agent: crate::agent::Agent,
}

/// Record `restore` behind the work already waiting, as Shoal's own,
/// returning its entry's ID. One already recorded keeps its place and waits
/// again.
pub fn record_waiting_restore(db: &Write<'_>, restore: &WaitingRestore) -> Result<QueueEntryId> {
    let now = UnixTime::now();
    let space = &restore.space;
    match restore_of(db, &restore.execution)? {
        Some(recorded) => {
            record::update(db, &recorded, |record| record.seen_at = Some(now))?;
        }
        None => {
            let id = QueueEntryId::generate();
            db.execute(
                "INSERT INTO agent_queue(id,kind,repository_id,state,space_id,execution_id)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                params![
                    id,
                    QueueKind::Restore,
                    space.repository_id(),
                    QueueState::Queued,
                    &space.id,
                    restore.execution,
                ],
            )?;
            let entry = StoredEntry {
                seen_at: Some(now),
                ..StoredEntry::new(space.name.clone(), restore.agent.clone(), now)
            };
            let queued = StoredQueued::Restore(RestoreEntry {
                entry,
                env: None,
                automatic: true,
            });
            record::put(db, &id, &queued)?;
        }
    }
    let id = (restore_of(db, &restore.execution)?)
        .context("the restore left the queue as it was recorded")?;
    ensure!(
        wait_again(db, &id)?,
        "the restore left the queue as it was recorded"
    );
    Ok(id)
}

/// Return the entry `id` to wait for admission, whether it waits or starts,
/// returning whether it is still in the queue.
pub fn wait_again(db: &Write<'_>, id: &QueueEntryId) -> Result<bool> {
    let from = [QueueState::Queued, QueueState::Starting];
    match QueueLifecycle::transition(db, id, &from, QueueState::Queued)? {
        Transition::Moved => Ok(true),
        // The column holds no state but those it moves from.
        Transition::Stale(_) | Transition::Gone => Ok(false),
    }
}

/// The entry of `execution`'s restore, while it is in the queue.
pub fn restore_of(db: &Connection, execution: &ExecutionId) -> Result<Option<QueueEntryId>> {
    Ok(db
        .query_row(
            "SELECT id FROM agent_queue WHERE execution_id=?1",
            [execution],
            |row| row.get(0),
        )
        .optional()?)
}

/// Return the entry `id` to the queue while it still starts, to be admitted
/// again.
pub fn return_start(db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
    match QueueLifecycle::transition(db, id, &[QueueState::Starting], QueueState::Queued)? {
        // One that waits again, or has left, has no start to give back.
        Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
    }
}

/// Return the entry `id` to the queue while it still starts, to be admitted
/// again in its place. A launch waits under a new entry ID, so that nothing
/// its start's worker sends later, such as its failure, reaches the next
/// start. A restore keeps its ID, which its execution keys.
pub fn requeue_start(db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
    let kind: Option<QueueKind> = db
        .query_row(
            "SELECT kind FROM agent_queue WHERE id=?1 AND state=?2",
            params![id, QueueState::Starting],
            |row| row.get(0),
        )
        .optional()?;
    match kind {
        Some(QueueKind::Launch) => renew_launch(db, id),
        Some(_) => return_start(db, id),
        None => Ok(()),
    }
}

/// Move the starting launch `id` to wait under a new entry ID, with its
/// place, record and blockers.
fn renew_launch(db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
    let renewed = QueueEntryId::generate();
    let seq: i64 = db.query_row("SELECT seq FROM agent_queue WHERE id=?1", [id], |row| {
        row.get(0)
    })?;
    let mut queued = record::get(db, id)?.context("a starting launch keeps its record")?;
    queued.entry_mut().seen_at = None;
    db.execute(
        "INSERT INTO agent_queue(id,kind,repository_id,state,space_id,scope_space_id)
         SELECT ?2,kind,repository_id,?3,space_id,scope_space_id FROM agent_queue WHERE id=?1",
        params![id, renewed, QueueState::Queued],
    )?;
    record::put(db, &renewed, &queued)?;
    db.execute(
        "UPDATE agent_queue_blockers SET entry_id=?2 WHERE entry_id=?1",
        params![id, renewed],
    )?;
    delete_entries(
        db,
        "DELETE FROM agent_queue WHERE id=?1 RETURNING execution_id",
        [id],
    )?;
    db.execute(
        "UPDATE agent_queue SET seq=?2 WHERE id=?1",
        params![renewed, seq],
    )?;
    Ok(())
}

/// Return `execution`'s restore to the queue while it still starts.
pub fn return_restore(db: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    match restore_of(db, execution)? {
        Some(id) => return_start(db, &id),
        None => Ok(()),
    }
}

/// The sequence number of the newest queue entry, even one that has left:
/// every entry queued later has a higher one, and it never falls.
pub fn last_seq(db: &rusqlite::Connection) -> Result<i64> {
    let seq: Option<i64> = db
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name='agent_queue'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(seq.unwrap_or(0))
}

/// The columns [`entry`] reads, of `agent_queue` with the record beside its
/// row.
pub const ENTRY_COLUMNS: &str = "id,kind,repository_id,state,space_id,execution_id,job,handle,
    scope_space_id,(SELECT record FROM queue_entries WHERE entry_id=agent_queue.id) AS record";

pub fn entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueueEntry> {
    let queued = record::queued(row)?;
    let narrowing = (queued.launch())
        .map(|launch| launch.narrowing.clone())
        .unwrap_or_default();
    let narrowing = shoal_store::narrowings::assigned(narrowing).map_err(|error| {
        let index = row.as_ref().column_index("record").unwrap_or_default();
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })?;
    let record = queued.into_entry();
    Ok(QueueEntry {
        id: row.get("id")?,
        kind: row.get("kind")?,
        repository_id: row.get("repository_id")?,
        name: record.name,
        agent: record.agent,
        mode: record.mode,
        narrowing,
        issue_title: record.issue_title,
        state: row.get("state")?,
        position: None,
        created_at: record.created_at,
        space_id: row.get("space_id")?,
        execution: row.get("execution_id")?,
        queued_by: row.get("scope_space_id")?,
        blockers: Vec::new(),
        waits_for_update: false,
        job: shoal_store::jobs::queued_job(row)?.map(Box::new),
        command: None,
        held_by: None,
        estimate: None,
        rank: None,
        error: None,
    })
}

#[cfg(test)]
mod tests;
