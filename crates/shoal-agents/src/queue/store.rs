//! The queue's rows.
use crate::follow_ups::FollowUps;
use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::agent_queue::{EntryState, Starts, StoredQueueEntry};
use shoal_store::among::Among;
use shoal_store::transitions::Transition;
use shoal_store::{Read, State, Write};

pub mod plans;
pub mod record;
#[cfg(any(test, feature = "test-support"))]
pub mod seeds;

pub use plans::{Planned, PlannedFields, PlannedItem, StoredSource};
pub use record::{Entry, last_number, number_at, transition};
use record::{LaunchEntry, RestoreEntry, StoredEntry, StoredQueued};

use super::blockers;
use crate::daemon::{Records, Removals};
use crate::model::QueueEntry;
use crate::model::{QueueRequest, QueuedJob, QueuedStart};
use crate::state::QueueKind;
use crate::state::QueueState;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::space_state::{PendingStart, StartKind};
use shoal_protocol::time::UnixTime;

/// Take the entries `ids` out of the queue, and drop the undelivered
/// retries of the ended executions whose restores went. Returns how many
/// it took out.
pub(crate) fn remove_entries(tx: &Write<'_>, ids: &[QueueEntryId]) -> Result<usize> {
    let mut removed = 0;
    for id in ids {
        let Some(entry) = record::remove(tx, id) else {
            continue;
        };
        removed += 1;
        if let Some(execution) = entry.execution() {
            crate::turn_retry::store::restore_ended(tx, execution)?;
        }
    }
    Ok(removed)
}

/// What a change of a record of the queue entry `entry` affects among the
/// protocol records: those of the space it starts in, whose agent waits
/// for it.
pub fn affected_by_entry(
    state: &State,
    entry: &QueueEntryId,
) -> Vec<shoal_protocol::subscriptions::changes::Affected> {
    let space =
        shoal_store::agent_queue::get(state, entry).and_then(|entry| entry.space_id.clone());
    space
        .map(shoal_protocol::subscriptions::changes::Affected::Space)
        .into_iter()
        .collect()
}

/// The entries in `state`, in the order they joined the queue.
pub fn in_state(state: &State, entry_state: EntryState) -> Vec<QueueEntryId> {
    (shoal_store::agent_queue::all(state).into_iter())
        .filter(|entry| entry.state == entry_state)
        .map(|entry| entry.id.clone())
        .collect()
}

/// The spaces entries of `kinds` start in, waiting or starting.
pub fn spaces_of_kinds(state: &State, kinds: &[QueueKind]) -> HashSet<SpaceId> {
    (shoal_store::agent_queue::all(state).into_iter())
        .filter(|entry| kinds.contains(&entry.kind()))
        .filter_map(|entry| entry.space_id.clone())
        .collect()
}

/// The IDs of `entries`.
pub(crate) fn ids<'s>(entries: impl IntoIterator<Item = Entry<'s>>) -> Vec<QueueEntryId> {
    (entries.into_iter())
        .map(|entry| entry.id().clone())
        .collect()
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
pub fn queued_rows(state: &State, records: &dyn crate::daemon::Records) -> Vec<QueuedRow> {
    let moving = records.spaces().moving_spaces(state);
    (record::entries(state).into_iter())
        .filter(|entry| entry.state() == QueueState::Queued)
        .map(|Entry { core, queued }| QueuedRow {
            blocked: super::blockers::records::held(state, &core.id),
            id: core.id.clone(),
            repository: core.repository_id.clone(),
            kind: core.kind(),
            execution: core.execution().cloned(),
            workspace: core.space_id.clone(),
            started_here: queued.env().is_some(),
            automatic: queued.automatic(),
            job: core.queued_job(),
            mode: queued.entry().mode.clone(),
            agent: queued.entry().agent.clone(),
            model: queued.requested_model().map(str::to_owned),
            moving: (core.space_id.as_ref()).is_some_and(|space| moving.contains(space)),
            at_once: queued.entry().starts_at_once,
            queued_at: queued.entry().created_at,
        })
        .collect()
}

/// The start the queued launch `queued` plans.
pub fn queued_start(queued: &StoredQueued) -> Result<QueuedStart> {
    let StoredQueued::Launch(launch) = queued else {
        anyhow::bail!("the queue entry is no launch");
    };
    launch.clone().planned().start()
}

/// A launch in the queue, with its record.
struct QueuedLaunchRecord<'s> {
    id: &'s QueueEntryId,
    repository: Option<&'s RepositoryId>,
    state: QueueState,
    launch: &'s LaunchEntry,
}

/// Each queued launch's record, waiting or starting, in the queue's order.
fn launches(state: &State) -> Vec<QueuedLaunchRecord<'_>> {
    (record::entries(state).into_iter())
        .filter_map(|entry| match entry.queued {
            StoredQueued::Launch(launch) => Some(QueuedLaunchRecord {
                id: &entry.core.id,
                repository: entry.core.repository_id.as_ref(),
                state: entry.state(),
                launch,
            }),
            StoredQueued::Restore(_) | StoredQueued::Job(_) => None,
        })
        .collect()
}

/// Once the space exists its links decide ownership, even while queued.
pub fn queued_issues(state: &State) -> HashSet<ItemRef> {
    record::entries(state)
        .into_iter()
        .filter(|entry| entry.space().is_none())
        .filter_map(|entry| entry.queued.launch()?.plan.issue().cloned())
        .collect()
}

/// The issue and the PR that each of the queue's launches starts on, by
/// its entry.
pub fn queued_items(state: &State) -> Vec<(QueueEntryId, PlannedItem)> {
    (launches(state).into_iter())
        .flat_map(|QueuedLaunchRecord { id, launch, .. }| {
            (launch.plan.items().into_iter()).map(move |item| (id.clone(), item))
        })
        .collect()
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
pub fn restores(state: &State) -> Vec<QueuedRestore> {
    record::entries(state)
        .into_iter()
        .filter_map(queued_restore)
        .collect()
}

pub(crate) fn restores_in(state: &State, space: &SpaceId) -> impl Iterator<Item = QueuedRestore> {
    record::of_space(state, space)
        .into_iter()
        .filter_map(queued_restore)
}

fn queued_restore(entry: Entry<'_>) -> Option<QueuedRestore> {
    let StoredQueued::Restore(restore) = entry.queued else {
        return None;
    };
    Some(QueuedRestore {
        id: entry.id().clone(),
        space: entry.space()?.clone(),
        execution: entry.core.execution()?.clone(),
        state: entry.state(),
        restore: restore.clone(),
    })
}

/// Whether a restore of the agent of `space` waits in the queue or starts.
pub(crate) fn restore_queued(state: &State, space: &SpaceId) -> bool {
    (shoal_store::agent_queue::of_space(state, space).iter())
        .any(|entry| entry.execution().is_some())
}

/// The restores that wait in the queue or start now, each with its space
/// and the execution it restores.
pub fn restoring(state: &State) -> Vec<(SpaceId, ExecutionId)> {
    (shoal_store::agent_queue::all(state).into_iter())
        .filter_map(|entry| Some((entry.space_id.clone()?, entry.execution()?.clone())))
        .collect()
}

/// The waiting launches in a repository that were queued with their
/// issue's labels, in order.
pub fn labelled_launches(state: &State) -> Vec<LabelledLaunch> {
    (launches(state).into_iter())
        .filter(|queued| queued.state == QueueState::Queued)
        .filter_map(|queued| {
            Some(LabelledLaunch {
                id: queued.id.clone(),
                repository: queued.repository?.clone(),
                labels: queued.launch.issue_labels.clone(),
            })
        })
        .collect()
}

/// A launch to record in the queue.
pub struct Launch {
    pub id: QueueEntryId,
    /// The repository of the space it starts in; none for a chat without
    /// one.
    pub repository: Option<RepositoryId>,
    pub request: LaunchRequest,
    pub state: EntryState,
    /// The recorded space the launch starts its agent in; none for a chat's
    /// its caller records once admitted.
    pub space: Option<SpaceId>,
    /// The space whose scoped process queued a chat's launch, in whose
    /// scope the launch records the chat.
    pub scope: Option<SpaceId>,
    /// What a launch waits for there.
    pub awaits: Awaits,
}

/// What a launch waits for before it may start.
#[derive(Debug, Clone, Copy, Default)]
pub enum Awaits {
    /// A retried setup, when the workspace's setup failed or never started.
    #[default]
    FailedSetup,
    /// A new workspace waits for its post-setup hook. A chat needs no setup.
    /// A pooled launch uses its reserved slot when `at_once`.
    NewSpace { at_once: bool },
}

/// What a launch asks for, a workspace's or a chat's, as its row records it.
pub struct LaunchRequest {
    pub name: shoal_protocol::space_names::SpaceName,
    pub start: QueuedStart,
    pub env: std::collections::BTreeMap<String, String>,
    pub assignment_blockers: Vec<Vec<String>>,
    pub blockers: Vec<shoal_protocol::progress::Blocker>,
    /// The spaces of other machines that `blockers` name.
    pub elsewhere: blockers::SpacesElsewhere,
    pub priority: Option<shoal_protocol::priority::Priority>,
}

impl From<QueueRequest> for LaunchRequest {
    fn from(request: QueueRequest) -> Self {
        Self {
            name: request.name,
            start: request.start,
            env: request.env,
            assignment_blockers: Vec::new(),
            blockers: request.blockers,
            elsewhere: blockers::SpacesElsewhere::default(),
            priority: None,
        }
    }
}

/// End the starting launches that created or opened `workspace` whose setup
/// failed, freeing their slots, whether or not their caller is still there to
/// end them. The launch left waiting for its setup takes their place.
fn end_failed_starts(tx: &Write<'_>, workspace: &SpaceId) -> Result<()> {
    let state = tx.state();
    let starting = (record::of_space(&state, workspace).into_iter())
        .filter(|entry| entry.kind() == QueueKind::Launch && entry.state() == QueueState::Starting);
    remove_entries(tx, &ids(starting))?;
    Ok(())
}

/// Whether an agent of `workspace`'s own waits in the queue or starts there.
/// The starting launches whose setup failed there do not count, since the
/// launch left waiting for that setup takes their place. Nor does an asleep
/// agent's waiting restore, which counts as its stopped agent.
pub fn queues_agent_in(state: &State, workspace: &SpaceId) -> Result<bool> {
    let failed_setup = setup_failed(state, workspace)?;
    Ok(
        (record::of_space(state, workspace).into_iter()).any(|entry| match entry.queued {
            StoredQueued::Launch(_) => !(failed_setup && entry.state() == QueueState::Starting),
            StoredQueued::Restore(_) => {
                !(entry.queued.automatic() && entry.state() == QueueState::Queued)
            }
            StoredQueued::Job(_) => false,
        }),
    )
}

/// The restores of an asleep agent of `workspace`, which Shoal queued on
/// its own, that wait in the queue.
pub fn asleep_restores(state: &State, workspace: &SpaceId) -> Vec<QueueEntryId> {
    let asleep = (record::of_space(state, workspace).into_iter()).filter(|entry| {
        entry.kind() == QueueKind::Restore
            && entry.state() == QueueState::Queued
            && entry.queued.automatic()
    });
    ids(asleep)
}

/// The entries of `space` of `kind`, waiting or starting.
fn of_space_kind<'s>(
    state: &'s State,
    space: &SpaceId,
    kind: QueueKind,
) -> impl Iterator<Item = &'s StoredQueueEntry> {
    (shoal_store::agent_queue::of_space(state, space).into_iter())
        .filter(move |entry| entry.kind() == kind)
}

/// Whether a launch waits in the queue or starts in `workspace`, holding
/// its one agent.
pub fn queues_launch_in(state: &State, workspace: &SpaceId) -> bool {
    of_space_kind(state, workspace, QueueKind::Launch)
        .next()
        .is_some()
}

/// The agent a launch that waits in the queue or starts in `workspace`
/// starts.
pub fn launching_agent_in(state: &State, workspace: &SpaceId) -> Option<crate::agent::Agent> {
    (record::of_space(state, workspace).into_iter())
        .find_map(|entry| Some(entry.queued.launch()?.entry.agent.clone()))
}

/// Whether a launch or a restore of the space `id`'s agent waits or starts
/// in the queue.
pub fn queues_agent_of(state: &State, id: &SpaceId) -> bool {
    (shoal_store::agent_queue::of_space(state, id).into_iter())
        .any(|entry| matches!(entry.kind(), QueueKind::Launch | QueueKind::Restore))
}

/// Whether the queue holds an entry of `repository`, waiting or starting.
pub fn queues_in(state: &State, repository: &RepositoryId) -> bool {
    !shoal_store::agent_queue::of_repository(state, repository).is_empty()
}

/// Whether the queue holds an entry of `repository` besides its waiting
/// CI jobs, which hold nothing in its directory yet.
pub fn queues_work_in(state: &State, repository: &RepositoryId) -> bool {
    (shoal_store::agent_queue::of_repository(state, repository).into_iter())
        .any(|entry| !(entry.kind() == QueueKind::Job && entry.state == EntryState::Queued))
}

/// Whether a queued launch waits to start its agent in `workspace`.
pub fn launch_waits_to_open(state: &State, workspace: &SpaceId) -> bool {
    of_space_kind(state, workspace, QueueKind::Launch)
        .any(|entry| entry.state == EntryState::Queued)
}

/// The launches that wait in the queue in a space, with the space each
/// starts its agent in.
pub(super) fn waiting_launches(state: &State) -> impl Iterator<Item = (Entry<'_>, &SpaceId)> {
    (record::entries(state).into_iter()).filter_map(|entry| {
        let waiting = entry.kind() == QueueKind::Launch && entry.state() == QueueState::Queued;
        let space = entry.core.space_id.as_ref().filter(|_| waiting)?;
        Some((entry, space))
    })
}

/// What the launches of `space` that wait in the queue leave to a
/// hand-over.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HandoverLaunches {
    /// A launch a package carries to another machine.
    pub carried: bool,
    /// A launch no package can carry, which keeps the space on this
    /// machine.
    pub held: bool,
}

pub(crate) fn handover_launches(state: &State, space: &SpaceId) -> Result<HandoverLaunches> {
    let mut launches = HandoverLaunches::default();
    let waiting = (record::of_space(state, space).into_iter())
        .filter(|entry| entry.kind() == QueueKind::Launch && entry.state() == QueueState::Queued);
    for entry in waiting {
        if waiting_entry(state, entry)?.kept().failed.is_some() {
            launches.held = true;
        } else {
            launches.carried = true;
        }
    }
    Ok(launches)
}

/// The launch waiting in the queue to start the agent of `space`, with its
/// priority and what it waits for besides its space's preparation.
pub fn waiting_launch(
    state: &State,
    space: &SpaceId,
) -> Result<Option<super::kept_launches::Waiting>> {
    let found = (record::of_space(state, space).into_iter())
        .find(|entry| entry.kind() == QueueKind::Launch && entry.state() == QueueState::Queued);
    found.map(|entry| waiting_entry(state, entry)).transpose()
}

fn waiting_entry(state: &State, entry: Entry<'_>) -> Result<super::kept_launches::Waiting> {
    Ok(super::kept_launches::Waiting {
        start: queued_start(entry.queued)?,
        assignment_blockers: entry
            .queued
            .launch()
            .context("missing queued launch")?
            .assignment_blockers
            .clone(),
        blockers: waited_for(state, entry.id()),
        priority: entry.queued.priority(),
    })
}

/// The blockers of the waiting launch `entry` besides its space's
/// preparation, in the order they were recorded.
pub(super) fn waited_for(state: &State, entry: &QueueEntryId) -> Vec<super::kept_launches::Waited> {
    (super::blockers::records::of_entry(state, entry).into_iter())
        .filter(|blocker| blocker.kind != crate::state::BlockerKind::Setup)
        .map(|blocker| super::kept_launches::Waited {
            kind: blocker.kind,
            target: blocker.target.clone(),
        })
        .collect()
}

/// Whether the queue starts the launch of the agent of `space` now.
pub(crate) fn launch_starts(state: &State, space: &SpaceId) -> bool {
    of_space_kind(state, space, QueueKind::Launch).any(|entry| entry.state == EntryState::Starting)
}

/// The first start of the agent of each space `among` covers that waits in
/// the queue or starts, or else its failed launch.
pub fn pending_starts(state: &State, among: &Among) -> HashMap<SpaceId, PendingStart> {
    let failed = PendingStart {
        kind: StartKind::Launch,
        state: QueueState::Failed,
    };
    let failed_spaces = super::failures::failed_spaces(state, among).into_iter();
    let mut pending: HashMap<SpaceId, PendingStart> =
        (failed_spaces).map(|space| (space, failed)).collect();
    for space in among.ids() {
        let first = (shoal_store::agent_queue::of_space(state, space).into_iter())
            .find_map(|entry| Some((pending_kind(entry.kind())?, entry.state)));
        if let Some((kind, entry_state)) = first {
            let start = PendingStart {
                kind,
                state: entry_state.into(),
            };
            pending.insert(space.clone(), start);
        }
    }
    pending
}

/// The kind of start an entry of `kind` makes of a space's agent.
fn pending_kind(kind: QueueKind) -> Option<StartKind> {
    match kind {
        QueueKind::Launch => Some(StartKind::Launch),
        QueueKind::Restore => Some(StartKind::Restore),
        QueueKind::Job | QueueKind::Command | QueueKind::SeedBuild => None,
    }
}

/// Whether an agent launch in the space `id`, or one of a chat its scoped
/// process queued that has not recorded the chat, waits in the queue or
/// starts.
pub fn has_queued_launch(state: &State, id: &SpaceId) -> bool {
    queued_launches(state, &Among::new([id])).contains(id)
}

/// The spaces `among` covers for which [`has_queued_launch`] holds.
pub fn queued_launches(state: &State, among: &Among) -> HashSet<SpaceId> {
    let ids: HashSet<&SpaceId> = among.ids().iter().collect();
    (shoal_store::agent_queue::all(state).into_iter())
        .filter(|entry| entry.kind() == QueueKind::Launch)
        .filter_map(|entry| entry.space_id.as_ref().or(entry.launch_scope()))
        .filter(|space| ids.contains(space))
        .cloned()
        .collect()
}

/// The agent the newest queue entry of the space `id` starts.
pub fn queued_agent(state: &State, id: &SpaceId) -> Option<crate::agent::Agent> {
    let newest = record::of_space(state, id).pop()?;
    Some(newest.queued.entry().agent.clone())
}

/// Whether `workspace`'s setup failed, or never started and runs in no
/// execution, as when the daemon refused it, either of which a retried
/// setup can ready.
fn setup_failed(state: &State, workspace: &SpaceId) -> Result<bool> {
    use crate::state::WorkspaceState;
    let facts = shoal_store::spaces::facts(state, workspace);
    Ok(match facts.and_then(|space| space.state) {
        Some(WorkspaceState::Failed) => true,
        Some(WorkspaceState::Preparing) => {
            shoal_store::executions::of_space(state, workspace).is_empty()
        }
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
) -> Result<FollowUps> {
    let waits_for_setup = ensure_recordable(&tx.read(), removals, launch)?;
    let workspace = launch_workspace(&tx.state(), launch)?;
    if let (Some(workspace), Awaits::FailedSetup) = (workspace, launch.awaits)
        && waits_for_setup
    {
        end_failed_starts(tx, workspace)?;
    }
    let at_once = matches!(launch.awaits, Awaits::NewSpace { at_once: true })
        && launch.request.blockers.is_empty()
        && !launch
            .space
            .as_ref()
            .is_some_and(|space| blockers::space_blocked(records, &tx.state(), space));
    let won = (launch.space.as_ref())
        .and_then(|space| super::setup_waits::won_start(&tx.state(), records, space));
    if let Some(space) = &launch.space {
        super::failures::replace(tx, space);
    }
    let request = &launch.request;
    let Planned {
        fields,
        plan,
        narrowing,
        issue_labels,
        source,
    } = Planned::of(&request.start);
    let firing = source.as_ref().and_then(StoredSource::firing).cloned();
    let now = UnixTime::now();
    let entry = StoredEntry {
        mode: fields.mode,
        issue_title: fields.issue_title,
        seen_at: (launch.state == EntryState::Starting).then_some(now),
        starts_at_once: at_once,
        asked_at_once: at_once && won.is_none_or(|claim| claim.asked_at_once),
        ..StoredEntry::new(request.name.clone(), fields.agent, now)
    };
    let row = StoredQueueEntry {
        id: launch.id.clone(),
        number: record::next_number(tx),
        state: launch.state,
        starts: Starts::Launch,
        repository_id: launch.repository.clone(),
        space_id: launch.space.clone(),
        scope_space_id: launch.scope.clone(),
    };
    let queued = StoredQueued::Launch(Box::new(LaunchEntry {
        entry,
        plan,
        assignment_blockers: request.assignment_blockers.clone(),
        env: request.env.clone(),
        narrowing,
        issue_labels,
        source,
        priority: request.priority,
    }));
    record::insert(tx, row, queued);
    if let (Some(firing), Some(space)) = (&firing, &launch.space) {
        super::firings::record(tx, firing, space, now);
    }
    let repository = launch.repository.as_ref();
    let blocked = (&launch.id, repository);
    blockers::record(tx, records, blocked, &request.blockers, &request.elsewhere)?;
    if let Some(workspace) = workspace
        && waits_for_setup
    {
        blockers::wait_for_setup(tx, &launch.id, workspace);
    }
    Ok(launch
        .space
        .as_ref()
        .map(FollowUps::settle)
        .unwrap_or_default())
}

/// The space `launch` starts its agent in when that space has a worktree,
/// whose setup the launch may wait for.
fn launch_workspace<'a>(state: &State, launch: &'a Launch) -> Result<Option<&'a SpaceId>> {
    Ok(match &launch.space {
        Some(space) if shoal_store::spaces::is_workspace(state, space) => Some(space),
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
            shoal_store::spaces::exists(tx.state(), space),
            "space {space} was removed"
        );
    }
    let workspace = launch_workspace(tx.state(), launch)?;
    let waits_for_setup = match (workspace, launch.awaits) {
        (Some(_), Awaits::NewSpace { .. }) => true,
        (Some(workspace), Awaits::FailedSetup) => {
            !launch.request.start.launch.now && setup_failed(tx.state(), workspace)?
        }
        (None, _) => false,
    };
    if let (Some(workspace), Awaits::FailedSetup) = (workspace, launch.awaits)
        && !waits_for_setup
    {
        shoal_store::require_ready(tx.state(), workspace)
            .context("start agents in a ready workspace")?;
    }
    if let Some(space) = &launch.scope {
        (removals.require_taking_work(tx, space))
            .context("the space that queued the launch is being removed")?;
    }
    if let Some(chat) = launch.space.as_ref().filter(|_| workspace.is_none()) {
        ensure!(
            !queues_launch_in(tx.state(), chat),
            "chat {chat} has an agent waiting in the agent queue"
        );
    }
    // The starts whose setup failed give way to a launch that waits there.
    let replaces_failed_starts = waits_for_setup && matches!(launch.awaits, Awaits::FailedSetup);
    let queued_there = workspace.is_some_and(|workspace| {
        of_space_kind(tx.state(), workspace, QueueKind::Launch).any(|entry| {
            entry.repository_id == launch.repository
                && !(replaces_failed_starts && entry.state == EntryState::Starting)
        })
    });
    ensure!(
        !queued_there,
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
    let state = tx.state();
    let Some(from) = record::entry(&state, from) else {
        return Ok(());
    };
    let mut copied = from.queued.clone();
    let entry = copied.entry_mut();
    entry.seen_at = None;
    entry.starts_at_once = false;
    entry.asked_at_once = false;
    let row = StoredQueueEntry {
        id: id.clone(),
        number: record::next_number(tx),
        state: EntryState::Queued,
        space_id: Some(workspace.clone()),
        ..from.core.clone()
    };
    record::insert(tx, row, copied);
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
    let id = match restore_of(&db.state(), &restore.execution) {
        Some(recorded) => {
            record::update(db, &recorded, |record| record.seen_at = Some(now))?;
            recorded
        }
        None => {
            let id = QueueEntryId::generate();
            let row = StoredQueueEntry {
                id: id.clone(),
                number: record::next_number(db),
                state: EntryState::Queued,
                starts: Starts::Restore {
                    execution_id: restore.execution.clone(),
                },
                repository_id: space.repository_id().cloned(),
                space_id: Some(space.id.clone()),
                scope_space_id: None,
            };
            let entry = StoredEntry {
                seen_at: Some(now),
                ..StoredEntry::new(space.name.clone(), restore.agent.clone(), now)
            };
            let queued = StoredQueued::Restore(RestoreEntry {
                entry,
                env: None,
                automatic: true,
            });
            record::insert(db, row, queued);
            id
        }
    };
    ensure!(
        wait_again(db, &id),
        "the restore left the queue as it was recorded"
    );
    Ok(id)
}

/// Return the entry `id` to wait for admission, whether it waits or starts,
/// returning whether it is still in the queue.
pub fn wait_again(db: &Write<'_>, id: &QueueEntryId) -> bool {
    let from = [EntryState::Queued, EntryState::Starting];
    match transition(db, id, &from, EntryState::Queued) {
        Transition::Moved => true,
        // An entry holds no state but those it moves from.
        Transition::Stale(_) | Transition::Gone => false,
    }
}

/// The entry of `execution`'s restore, while it is in the queue.
pub fn restore_of(state: &State, execution: &ExecutionId) -> Option<QueueEntryId> {
    let entry = shoal_store::agent_queue::of_execution(state, execution)?;
    Some(entry.id.clone())
}

/// Return the entry `id` to the queue while it still starts, to be admitted
/// again.
pub fn return_start(db: &Write<'_>, id: &QueueEntryId) {
    match transition(db, id, &[EntryState::Starting], EntryState::Queued) {
        // One that waits again, or has left, has no start to give back.
        Transition::Moved | Transition::Stale(_) | Transition::Gone => {}
    }
}

/// Return the entry `id` to the queue while it still starts, to be admitted
/// again in its place. A launch waits under a new entry ID, so that nothing
/// its start's worker sends later, such as its failure, reaches the next
/// start. A restore keeps its ID, which its execution keys.
pub fn requeue_start(db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
    let state = db.state();
    let starting = shoal_store::agent_queue::get(&state, id)
        .filter(|entry| entry.state == EntryState::Starting);
    match starting.map(StoredQueueEntry::kind) {
        Some(QueueKind::Launch) => renew_launch(db, id),
        Some(_) => {
            return_start(db, id);
            Ok(())
        }
        None => Ok(()),
    }
}

/// Move the starting launch `id` to wait under a new entry ID, with its
/// place, record and blockers.
fn renew_launch(db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
    let state = db.state();
    let entry = record::entry(&state, id).context("a starting launch keeps its record")?;
    let renewed = QueueEntryId::generate();
    let mut queued = entry.queued.clone();
    queued.entry_mut().seen_at = None;
    let row = StoredQueueEntry {
        id: renewed.clone(),
        state: EntryState::Queued,
        ..entry.core.clone()
    };
    record::insert(db, row, queued);
    super::blockers::records::move_entry(db, id, &renewed);
    remove_entries(db, std::slice::from_ref(id))?;
    Ok(())
}

/// Return `execution`'s restore to the queue while it still starts.
pub fn return_restore(db: &Write<'_>, execution: &ExecutionId) {
    if let Some(id) = restore_of(&db.state(), execution) {
        return_start(db, &id);
    }
}

/// What the queue shows of `entry`.
pub fn entry(entry: Entry<'_>) -> Result<QueueEntry> {
    let Entry { core, queued } = entry;
    let narrowing = (queued.launch())
        .map(|launch| launch.narrowing.clone())
        .unwrap_or_default();
    let narrowing = shoal_store::narrowings::assigned(narrowing)?;
    let record = queued.clone().into_entry();
    Ok(QueueEntry {
        id: core.id.clone(),
        kind: core.kind(),
        repository_id: core.repository_id.clone(),
        name: record.name,
        agent: record.agent,
        mode: record.mode,
        narrowing,
        issue_title: record.issue_title,
        state: core.state.into(),
        position: None,
        created_at: record.created_at,
        space_id: core.space_id.clone(),
        execution: core.execution().cloned(),
        queued_by: core.scope_space_id.clone(),
        blockers: Vec::new(),
        setup_hold: None,
        wait: None,
        job: core.queued_job().map(Box::new),
        command: None,
        estimate: None,
        rank: None,
        error: None,
    })
}

#[cfg(test)]
mod tests;
