//! The queue's rows.
use std::collections::HashSet;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::transitions::Transition;

mod plans;
pub mod record;
#[cfg(any(test, feature = "test-support"))]
pub mod seeds;

use plans::PlannedColumns;
pub use plans::{LaunchEnv, read_source};
pub use plans::{PlannedFields, PlannedItem, planned_issue, planned_start};
use record::StoredEntry;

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
    /// Whether a recorded move takes its space, which holds it until the
    /// move ends.
    pub moving: bool,
    /// Whether it waits for a blocker besides its own setup, such as other
    /// work or a machine's claim of its pooled start, and so for no room
    /// until then.
    pub blocked: bool,
}

/// The waiting rows of the queue, in order.
pub fn queued_rows(db: &rusqlite::Connection) -> Result<Vec<QueuedRow>> {
    Ok(db
        .prepare(
            "SELECT id,repository_id,kind,execution_id,space_id,env IS NOT NULL,automatic,job,record,
                handle,
                EXISTS (SELECT 1 FROM moving_spaces m WHERE m.space_id=agent_queue.space_id),
                EXISTS (SELECT 1 FROM agent_queue_blockers b
                    WHERE b.entry_id=agent_queue.id AND b.kind!=?2)
             FROM agent_queue WHERE state=?1 ORDER BY seq",
        )?
        .query_map(params![QueueState::Queued, BlockerKind::Setup], |row| {
            let record = record::of(row)?;
            Ok(QueuedRow {
                id: row.get(0)?,
                repository: row.get(1)?,
                kind: row.get(2)?,
                execution: row.get(3)?,
                workspace: row.get(4)?,
                started_here: row.get(5)?,
                automatic: row.get(6)?,
                job: shoal_store::jobs::queued_job(row)?,
                mode: record.mode,
                agent: record.agent,
                moving: row.get(10)?,
                blocked: row.get(11)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The start the queued launch `row` plans.
pub fn queued_start(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueuedStart> {
    planned_start(row, record::planned(record::of(row)?))
}

/// The issues the queue's launches start on, waiting or starting.
pub fn queued_issues(db: &rusqlite::Connection) -> Result<HashSet<ItemRef>> {
    let mut statement = db.prepare("SELECT plan FROM agent_queue WHERE kind=?1")?;
    let issues = statement.query_map([QueueKind::Launch], planned_issue)?;
    let issues = issues.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(issues.into_iter().flatten().collect())
}

/// The issue and the PR that each of the queue's launches starts on, by
/// its entry.
pub fn queued_items(db: &rusqlite::Connection) -> Result<Vec<(QueueEntryId, PlannedItem)>> {
    let mut statement =
        db.prepare("SELECT id, plan FROM agent_queue WHERE kind=?1 ORDER BY seq")?;
    let rows = statement.query_map([QueueKind::Launch], |row| {
        Ok((row.get::<_, QueueEntryId>(0)?, plans::planned_items(row)?))
    })?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((rows.into_iter())
        .flat_map(|(id, items)| items.into_iter().map(move |item| (id.clone(), item)))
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
    let rows = db
        .prepare(
            "SELECT id,repository_id,issue_labels FROM agent_queue
             WHERE kind=?1 AND state=?2
                AND repository_id IS NOT NULL AND issue_labels IS NOT NULL
             ORDER BY seq",
        )?
        .query_map(params![QueueKind::Launch, QueueState::Queued], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<(QueueEntryId, RepositoryId, String)>>>()?;
    Ok((rows.into_iter())
        .map(|(id, repository, labels)| LabelledLaunch {
            id,
            repository,
            labels: plans::read_labels(&labels).unwrap_or_default(),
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
    /// A machine's claim of the pooled start that recorded the new
    /// workspace, which holds its preparation too.
    Claim,
}

/// What a launch asks for, a workspace's or a chat's, as its row records it.
pub struct LaunchRequest {
    pub name: shoal_protocol::space_names::SpaceName,
    pub start: QueuedStart,
    pub env: std::collections::BTreeMap<String, String>,
    pub blockers: Vec<shoal_protocol::progress::Blocker>,
    pub priority: Option<shoal_schedule::priority::Priority>,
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
    shoal_store::exists(
        tx,
        "SELECT 1 FROM agent_queue WHERE space_id=?1
         AND kind IN (?2,?3) AND NOT (?5 AND kind=?2 AND state=?4)
         AND NOT (kind=?3 AND automatic AND state=?6)",
        params![
            workspace,
            QueueKind::Launch,
            QueueKind::Restore,
            QueueState::Starting,
            setup_failed(tx, workspace)?,
            QueueState::Queued
        ],
    )
}

/// The restores of an asleep agent of `workspace`, which Shoal queued on
/// its own, that wait in the queue.
pub fn asleep_restores(tx: &Connection, workspace: &SpaceId) -> Result<Vec<QueueEntryId>> {
    Ok(tx
        .prepare(
            "SELECT id FROM agent_queue WHERE space_id=?1 AND kind=?2 AND automatic AND state=?3",
        )?
        .query_map(
            params![workspace, QueueKind::Restore, QueueState::Queued],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?)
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

/// The first start of the agent of the space `id` that waits in the queue
/// or starts, or else its failed launch.
pub fn pending_start(db: &rusqlite::Connection, id: &SpaceId) -> Result<Option<PendingStart>> {
    let queued = db
        .query_row(
            "SELECT kind,state FROM agent_queue WHERE space_id=?1 AND kind IN (?2,?3)
                ORDER BY seq LIMIT 1",
            params![id, StartKind::Launch, StartKind::Restore],
            |row| {
                Ok(PendingStart {
                    kind: row.get(0)?,
                    state: row.get(1)?,
                })
            },
        )
        .optional()?;
    if queued.is_some() {
        return Ok(queued);
    }
    let failed = shoal_store::exists(db, "SELECT 1 FROM failed_launches WHERE space_id=?1", [id])?;
    Ok(failed.then_some(PendingStart {
        kind: StartKind::Launch,
        state: QueueState::Failed,
    }))
}

/// Whether an agent launch in the space `id`, or one of a chat its scoped
/// process queued that has not recorded the chat, waits in the queue or
/// starts.
pub fn has_queued_launch(db: &rusqlite::Connection, id: &SpaceId) -> Result<bool> {
    shoal_store::exists(
        db,
        "SELECT 1 FROM agent_queue WHERE kind=?2 AND (space_id=?1
            OR (scope_space_id=?1 AND space_id IS NULL))",
        params![id, QueueKind::Launch],
    )
}

/// The agent the newest queue entry of the space `id` starts.
pub fn queued_agent(
    db: &rusqlite::Connection,
    id: &SpaceId,
) -> Result<Option<crate::agent::Agent>> {
    let newest = db
        .query_row(
            "SELECT record FROM agent_queue WHERE space_id=?1 ORDER BY rowid DESC LIMIT 1",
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
    let waits_for_setup = ensure_recordable(tx, removals, launch)?;
    let workspace = launch_workspace(tx, launch)?;
    if let (Some(workspace), Awaits::FailedSetup) = (workspace, launch.awaits)
        && waits_for_setup
    {
        end_failed_starts(tx, workspace)?;
    }
    let at_once = matches!(launch.awaits, Awaits::Preparation { at_once: true });
    let claim = matches!(launch.awaits, Awaits::Claim);
    if let Some(space) = &launch.space {
        super::failures::replace(tx, space)?;
    }
    let request = &launch.request;
    let planned = PlannedColumns::of(&request.start);
    let now = UnixTime::now();
    let fields = planned.fields;
    let record = StoredEntry {
        mode: fields.mode,
        issue_title: fields.issue_title,
        seen_at: (launch.state == QueueState::Starting).then_some(now),
        starts_at_once: at_once,
        ..StoredEntry::new(request.name.clone(), fields.agent, now)
    };
    tx.execute(
        "INSERT INTO agent_queue(id,kind,repository_id,plan,env,state,space_id,narrowing,
            scope_space_id,priority,issue_labels,source,record)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![
            launch.id,
            QueueKind::Launch,
            launch.repository,
            planned.plan,
            Json::<plans::LaunchEnv>::new(request.env.clone()),
            launch.state,
            launch.space,
            planned.narrowing,
            launch.scope,
            request.priority,
            planned.issue_labels,
            planned.source,
            record.json(),
        ],
    )?;
    let repository = launch.repository.as_ref();
    blockers::record(tx, records, &launch.id, repository, &request.blockers)?;
    if let Some(workspace) = workspace
        && waits_for_setup
    {
        blockers::wait_for_setup(tx, &launch.id, workspace)?;
    }
    if let (Some(space), true) = (&launch.space, claim) {
        blockers::wait_for_placement(tx, &launch.id, space)?;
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
pub fn ensure_recordable(
    tx: &Connection,
    removals: &dyn Removals,
    launch: &Launch,
) -> Result<bool> {
    if let Some(repository) = &launch.repository {
        ensure!(
            !shoal_store::repository_removing(tx, repository)?,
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
        (Some(_), Awaits::Preparation { .. } | Awaits::Claim) => true,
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
    let Some(copied) = record::get(tx, from)? else {
        return Ok(());
    };
    let copied = StoredEntry {
        seen_at: None,
        starts_at_once: false,
        ..copied
    };
    tx.execute(
        "INSERT INTO agent_queue(id,kind,repository_id,plan,env,state,space_id,narrowing,
            scope_space_id,priority,issue_labels,source,record)
         SELECT ?2,kind,repository_id,plan,env,?3,?4,narrowing,scope_space_id,priority,
            issue_labels,source,?5
         FROM agent_queue WHERE id=?1",
        params![from, id, QueueState::Queued, workspace, copied.json()],
    )?;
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
            let record = StoredEntry {
                seen_at: Some(now),
                ..StoredEntry::new(space.name.clone(), restore.agent.clone(), now)
            };
            db.execute(
                "INSERT INTO agent_queue(id,kind,repository_id,state,space_id,execution_id,automatic,
                    record)
                 VALUES (?1,?2,?3,?4,?5,?6,1,?7)",
                params![
                    QueueEntryId::generate(),
                    QueueKind::Restore,
                    space.repository_id.as_ref(),
                    QueueState::Queued,
                    &space.id,
                    restore.execution,
                    record.json(),
                ],
            )?;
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

pub const ENTRY_COLUMNS: &str =
    "id,kind,repository_id,narrowing,state,space_id,execution_id,job,handle,scope_space_id,record";

pub fn entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueueEntry> {
    let record = record::of(row)?;
    Ok(QueueEntry {
        id: row.get("id")?,
        kind: row.get("kind")?,
        repository_id: row.get("repository_id")?,
        name: record.name,
        agent: record.agent,
        mode: record.mode,
        narrowing: shoal_store::narrowing(row, "narrowing")?,
        issue_title: record.issue_title,
        state: row.get("state")?,
        position: None,
        created_at: record.created_at,
        space_id: row.get("space_id")?,
        execution: row.get("execution_id")?,
        queued_by: row.get("scope_space_id")?,
        blockers: Vec::new(),
        waits_for_update: false,
        base: record.base_branch,
        job: shoal_store::jobs::queued_job(row)?.map(Box::new),
        command: None,
        held_by: None,
        rank: None,
        error: None,
    })
}

#[cfg(test)]
mod tests;
