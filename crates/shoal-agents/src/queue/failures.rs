//! Launches whose start failed. Each stays on its space as a failed entry until
//! `shoal resume` queues it again, a new launch replaces it or the space goes.
use super::store::Entry;
use shoal_daemon_base::callers::Caller;

use shoal_store::agent_queue::EntryState;
use shoal_store::among::Among;
use shoal_store::{State, Write};
use std::collections::HashSet;

use anyhow::{Context as _, Result};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::protocol::RetryStart;
use shoal_protocol::space_names::SpaceName;

use super::limits::Unadmittable;
use super::store::{
    Awaits, Launch, LaunchRequest, Planned, PlannedFields, insert_launch, record,
    record::StoredQueued,
};
use crate::Agents;
use crate::agent::Agent;
use crate::alerting::Alerting;
use crate::config::modes::ModeName;
use crate::daemon::Daemon;
use crate::daemon::{Records, Removals};
use crate::follow_ups::FollowUps;
use crate::model::{KeptLaunch, LaunchBlocker, QueueEntry, QueuedStart};
use crate::state::QueueKind;
use crate::state::QueueState;
use crate::time::UnixTime;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::alerts::AlertKind;
use shoal_selectors::Selector;

/// A starting entry that failed: its name, and the space it was to start
/// its agent in, if it named one, which keeps it as its failed launch when
/// `kept`.
pub struct Failed {
    pub name: SpaceName,
    pub space: Option<SpaceId>,
    pub kept: bool,
}

/// End the starting entry `id`, which failed with `error`: a launch in a
/// recorded space stays as that space's failed launch, and anything else
/// goes. `None` once the entry is gone, as with its removed space.
pub fn end_start(
    tx: &Write<'_>,
    id: &QueueEntryId,
    error: &str,
) -> Result<(Option<Failed>, FollowUps)> {
    end_launch(tx, id, EntryState::Starting, Ended::Failed(error))
}

/// End the waiting launch `id`, which can never start for `error`, as
/// [`end_start`] ends a starting one. A launch whose space a move took
/// since the pass read the queue stays, since its agent starts where the
/// move ends.
fn end_waiting(
    tx: &Write<'_>,
    id: &QueueEntryId,
    error: &str,
    moving: &HashSet<SpaceId>,
) -> Result<(Option<Failed>, FollowUps)> {
    if super::dispatch::entry_space_moving(&tx.state(), id, moving) {
        return Ok((None, FollowUps::default()));
    }
    end_launch(tx, id, EntryState::Queued, Ended::Failed(error))
}

/// End the entry `id` in `state` as `ended` says, as [`end_start`] says.
fn end_launch(
    tx: &Write<'_>,
    id: &QueueEntryId,
    expected: EntryState,
    ended: Ended<'_>,
) -> Result<(Option<Failed>, FollowUps)> {
    let state = tx.state();
    let Some(entry) = record::entry(&state, id) else {
        return Ok((None, FollowUps::default()));
    };
    anyhow::ensure!(
        entry.core.state == expected,
        "queue entry is no longer {}",
        expected.as_str()
    );
    let (name, space) = (
        entry.queued.entry().name.clone(),
        entry.core.space_id.clone(),
    );
    let kept = match &space {
        Some(space) => keep(tx, entry, space, ended)?,
        None => false,
    };
    super::store::remove_entries(tx, std::slice::from_ref(id))?;
    let failed = Failed { name, space, kept };
    Ok((Some(failed), FollowUps::wake_queue()))
}

/// Keep the launch `id` as the failed launch, as `ended` says, of `space`,
/// the space it starts its agent in, replacing the one it had, returning
/// whether that space is recorded.
fn keep(tx: &Write<'_>, entry: Entry<'_>, space: &SpaceId, ended: Ended<'_>) -> Result<bool> {
    if shoal_store::spaces::facts(&tx.state(), space).is_none() {
        return Ok(false);
    }
    let StoredQueued::Launch(launch) = entry.queued else {
        return Ok(false);
    };
    let failure = Failure {
        id: entry.id(),
        space,
        repository: entry.core.repository_id.clone(),
        scope: entry.core.scope_space_id.clone(),
        name: launch.entry.name.clone(),
        created_at: launch.entry.created_at,
        env: launch.env.clone(),
        priority: launch.priority,
        assignment_blockers: launch.assignment_blockers.clone(),
        blockers: super::kept_launches::saved_blockers(&tx.state(), entry.id()),
        ended,
    };
    insert(tx, failure, launch.clone().planned());
    Ok(true)
}

/// Keep `kept`, the launch of the agent of `space` that the space's removal
/// record kept, as the space's failed launch. One that failed, or that
/// waited for what the record could not keep, stays failed with why until
/// `shoal resume`. Any other waits for a resume, as the resume of a restored
/// space's agents does: once the space is prepared here, or as `shoal
/// resume` asks. The daemon starts it in `env`.
pub fn keep_carried(
    tx: &Write<'_>,
    space: &SpaceId,
    kept: &KeptLaunch,
    env: std::collections::BTreeMap<String, String>,
) -> Result<()> {
    let facts = shoal_store::spaces::facts(&tx.state(), space)
        .with_context(|| format!("space {space} was removed"))?;
    replace(tx, space);
    let ended = match &kept.failed {
        Some(error) => Ended::Failed(error),
        None => Ended::SetAside(SetAside::Restored),
    };
    let failure = Failure {
        id: &QueueEntryId::generate(),
        space,
        repository: facts.repository,
        scope: None,
        name: facts.name.into(),
        created_at: UnixTime::now(),
        env,
        priority: kept.priority,
        assignment_blockers: kept.assignment_blockers.clone(),
        blockers: kept.blockers.clone(),
        ended,
    };
    insert(tx, failure, Planned::of(&kept.start));
    Ok(())
}

/// Why a launch leaves the queue for its space's failed launch.
#[derive(Clone, Copy)]
enum Ended<'a> {
    /// Its start failed with this error.
    Failed(&'a str),
    /// It never failed, and waits there for a resume.
    SetAside(SetAside),
}

impl Ended<'_> {
    /// The error its failed launch shows.
    fn error(&self) -> &str {
        match self {
            Self::Failed(error) => error,
            Self::SetAside(set_aside) => set_aside.error(),
        }
    }

    fn set_aside(&self) -> Option<SetAside> {
        match self {
            Self::Failed(_) => None,
            Self::SetAside(set_aside) => Some(*set_aside),
        }
    }
}

/// Why a launch that never failed waits as its space's failed launch, which
/// each later package of the space carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SetAside {
    /// A hand-over set it aside as its space left this machine.
    Left,
    /// The restore of its space kept it from the space's removal record, and
    /// it waits for the resume of the space's agents.
    Restored,
}

impl SetAside {
    fn error(self) -> &'static str {
        match self {
            Self::Left => "its space left this machine, where shoal resume queues it again",
            Self::Restored => "it waits for the resume of its restored space's agents",
        }
    }
}

/// What a failed launch keeps beside the start it plans.
struct Failure<'a> {
    id: &'a QueueEntryId,
    space: &'a SpaceId,
    repository: Option<RepositoryId>,
    scope: Option<SpaceId>,
    name: SpaceName,
    created_at: UnixTime,
    env: std::collections::BTreeMap<String, String>,
    priority: Option<shoal_protocol::priority::Priority>,
    assignment_blockers: Vec<Vec<String>>,
    blockers: Vec<LaunchBlocker>,
    ended: Ended<'a>,
}

/// Record `failure`, whose launch plans `planned`, replacing the failed
/// launch of the same ID or space.
fn insert(tx: &Write<'_>, failure: Failure<'_>, planned: Planned) {
    let Planned {
        fields,
        plan,
        narrowing,
        issue_labels,
        source,
    } = planned;
    let record = StoredFailure {
        name: failure.name,
        agent: fields.agent,
        created_at: failure.created_at,
        mode: fields.mode,
        issue_title: fields.issue_title,
        scope: failure.scope,
        error: failure.ended.error().to_owned(),
        set_aside: failure.ended.set_aside(),
        assignment_blockers: failure.assignment_blockers,
        blockers: failure.blockers,
        failed_at: UnixTime::now(),
    };
    let failed = stored::StoredFailedLaunch {
        id: failure.id.clone(),
        space_id: failure.space.clone(),
        repository_id: failure.repository,
        issue_labels,
        plan,
        env: failure.env,
        narrowing,
        priority: failure.priority,
        source,
        failure: record,
    };
    stored::put(tx, failed);
}

/// Give the failed launch `id` the permissions whose keys `given` sets,
/// refusing one no longer failed.
pub fn give(
    tx: &Write<'_>,
    id: &QueueEntryId,
    given: std::collections::BTreeMap<String, String>,
) -> Result<()> {
    let state = tx.state();
    let failed = stored::get(&state, id).context(format!("{id} no longer waits to be restored"))?;
    let given = stored::StoredFailedLaunch {
        narrowing: given,
        ..failed.clone()
    };
    stored::put(tx, given);
    Ok(())
}

/// Set each launch that waits in the queue to start the agent of `space`,
/// which leaves this machine, aside as that space's failed launch: no boot
/// here starts it, and `shoal resume` queues it again if the space stays.
fn set_waiting_aside(tx: &Write<'_>, space: &SpaceId) -> Result<FollowUps> {
    let state = tx.state();
    let waiting = super::store::ids(
        (record::of_space(&state, space).into_iter()).filter(|entry| {
            entry.kind() == QueueKind::Launch && entry.state() == QueueState::Queued
        }),
    );
    let mut follow_ups = FollowUps::default();
    for id in waiting {
        let left = Ended::SetAside(SetAside::Left);
        let (_, ended) = end_launch(tx, &id, EntryState::Queued, left)?;
        follow_ups = follow_ups.and(ended);
    }
    Ok(follow_ups)
}

/// Drop the failed launch of `space`, which a new launch there replaces.
pub fn replace(tx: &Write<'_>, space: &SpaceId) {
    if let Some(failed) = stored::of_space(&tx.state(), space) {
        stored::forget(tx, &failed.id);
    }
}

/// What a failed launch keeps of its failure and of the entry it was.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredFailure {
    /// The name of the space it starts in.
    name: SpaceName,
    agent: Agent,
    /// When it joined the queue.
    created_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<ModeName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issue_title: Option<String>,
    /// The space that queued it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope: Option<SpaceId>,
    error: String,
    /// Why a launch that never failed waits here; none for one whose start
    /// failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    set_aside: Option<SetAside>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) blockers: Vec<LaunchBlocker>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) assignment_blockers: Vec<Vec<String>>,
    failed_at: UnixTime,
}

impl StoredFailure {
    fn planned(&self) -> PlannedFields {
        PlannedFields {
            agent: self.agent.clone(),
            mode: self.mode.clone(),
            issue_title: self.issue_title.clone(),
        }
    }
}

/// The failed launch `failed` as a failed entry with its error.
fn failed_entry(failed: &stored::StoredFailedLaunch) -> Result<QueueEntry> {
    let failure = &failed.failure;
    Ok(QueueEntry {
        id: failed.id.clone(),
        kind: QueueKind::Launch,
        repository_id: failed.repository_id.clone(),
        name: failure.name.clone(),
        agent: failure.agent.clone(),
        mode: failure.mode.clone(),
        narrowing: shoal_store::narrowings::assigned(failed.narrowing.clone())?,
        issue_title: failure.issue_title.clone(),
        state: QueueState::Failed,
        position: None,
        created_at: failure.created_at,
        space_id: Some(failed.space_id.clone()),
        execution: None,
        queued_by: failure.scope.clone(),
        blockers: Vec::new(),
        setup_hold: None,
        wait: None,
        job: None,
        command: None,
        estimate: None,
        rank: None,
        error: Some(failure.error.clone()),
    })
}

/// Every failed launch of a recorded space as a failed entry with its
/// error, the oldest failure first.
pub fn entries(state: &State) -> Result<Vec<QueueEntry>> {
    let recorded: HashSet<SpaceId> = (shoal_store::spaces::all_facts(state).into_iter())
        .map(|space| space.id)
        .collect();
    let mut failed: Vec<_> = (stored::all(state))
        .filter(|failed| recorded.contains(&failed.space_id))
        .collect();
    failed.sort_by(|a, b| (a.failure.failed_at, &a.id).cmp(&(b.failure.failed_at, &b.id)));
    failed.into_iter().map(failed_entry).collect()
}

/// The spaces `among` covers whose launch failed.
pub(crate) fn failed_spaces(state: &State, among: &Among) -> HashSet<SpaceId> {
    (stored::all(state))
        .filter(|failed| among.ids().contains(&failed.space_id))
        .map(|failed| failed.space_id.clone())
        .collect()
}

/// Queue the failed launch `id` again as it was, behind the work already
/// waiting, returning its new entry's ID. A new ID keeps what
/// the failed start's worker sends later, such as its failure, from
/// reaching the new start.
fn requeue(
    tx: &Write<'_>,
    id: &QueueEntryId,
    records: &dyn Records,
    removals: &dyn Removals,
) -> Result<(QueueEntryId, FollowUps)> {
    let state = tx.state();
    let failed = stored::get(&state, id).context("the launch no longer waits to be restored")?;
    let space = failed.space_id.clone();
    (shoal_store::spaces::facts(&tx.state(), &space))
        .context("the launch no longer waits to be restored")?;
    let launch = Launch {
        id: QueueEntryId::generate(),
        ..failed_launch(failed)?
    };
    let settlement = insert_launch(tx, records, removals, &launch)?;
    super::blockers::restore(tx, &launch.id, &failed.failure.blockers);
    Ok((launch.id, settlement.and(FollowUps::wake_queue())))
}

/// The launch `failed` keeps, waiting in the queue again.
fn failed_launch(failed: &stored::StoredFailedLaunch) -> Result<Launch> {
    let start = failed_start(failed)?;
    let request = LaunchRequest {
        start,
        name: failed.failure.name.clone(),
        env: failed.env.clone(),
        assignment_blockers: failed.failure.assignment_blockers.clone(),
        blockers: Vec::new(),
        elsewhere: Default::default(),
        priority: failed.priority,
    };
    Ok(Launch {
        id: failed.id.clone(),
        repository: failed.repository_id.clone(),
        request,
        state: EntryState::Queued,
        space: Some(failed.space_id.clone()),
        scope: failed.failure.scope.clone(),
        awaits: Awaits::FailedSetup,
    })
}

/// The failed launch of `space`, with the start it plans.
pub fn failed_launch_of_space(
    state: &State,
    space: &SpaceId,
) -> Result<Option<super::kept_launches::Failed>> {
    let Some(failed) = stored::of_space(state, space) else {
        return Ok(None);
    };
    Ok(Some(super::kept_launches::Failed {
        start: failed_start(failed)?,
        error: failed.failure.error.clone(),
        set_aside: failed.failure.set_aside.is_some(),
        assignment_blockers: failed.failure.assignment_blockers.clone(),
        blockers: failed.failure.blockers.clone(),
        priority: failed.priority,
    }))
}

/// The start `failed` plans.
fn failed_start(failed: &stored::StoredFailedLaunch) -> Result<QueuedStart> {
    let planned = Planned {
        fields: failed.failure.planned(),
        plan: failed.plan.clone(),
        narrowing: failed.narrowing.clone(),
        issue_labels: failed.issue_labels.clone(),
        source: failed.source.clone(),
    };
    planned.start()
}

/// End the starting entry `id`, which failed with `error`, and the restart
/// in a new wrapper that it started, in one transaction, so no dispatch pass
/// finds that restart without its entry. `alerting` records its notice.
pub(crate) fn fail_start(
    tx: &Write<'_>,
    alerting: &Alerting,
    id: &QueueEntryId,
    error: &str,
) -> Result<FollowUps> {
    failure(tx, alerting, id, end_start(tx, id, error)?, error)
}

fn failure(
    tx: &Write<'_>,
    alerting: &Alerting,
    id: &QueueEntryId,
    (failed, wake): (Option<Failed>, FollowUps),
    error: &str,
) -> Result<FollowUps> {
    let Some(failed) = failed else {
        return Ok(wake);
    };
    let failures = alerting.restart_failures();
    let renewal = crate::control::restart::renewal::fail_started_by(tx, id, error, failures)?;
    let settlement = (failed.space.as_ref())
        .map(FollowUps::settle)
        .unwrap_or_default();
    let notice = match (failed.space, failed.kept) {
        (Some(space), true) => launch_failed(tx, alerting, &space, error)?,
        (space, _) => queue_failure(tx, alerting, failed.name, space, error)?,
    };
    Ok(wake.and(renewal).and(settlement).and(notice))
}

pub(super) fn queue_failure(
    tx: &Write<'_>,
    alerting: &Alerting,
    name: SpaceName,
    space: Option<SpaceId>,
    error: &str,
) -> Result<FollowUps> {
    let message = format!("{name} did not start from the agent queue: {error}");
    let kind = AlertKind::QueueFailed;
    match space {
        Some(space) => alerting.notify_space(tx, (&name, &space), kind, message),
        None => alerting.notify_named(tx, Some(&name), kind, message),
    }
}

/// Tell the starter of `space`, whose kept launch failed with `error`, the
/// agent of the nearest space above it with one, or else the user, naming
/// what starts its agent again and what removes it; nothing once the space
/// is gone.
pub(super) fn launch_failed(
    tx: &Write<'_>,
    alerting: &Alerting,
    space: &SpaceId,
    error: &str,
) -> Result<FollowUps> {
    let Some(facts) = shoal_store::spaces::facts(&tx.state(), space) else {
        return Ok(FollowUps::default());
    };
    let (name, number) = (SpaceName::from(facts.name), Selector::from(facts.number));
    let message = format!(
        "{name} did not start: {error}; `shoal resume {number}` starts its agent again, and `shoal rm {number}` removes the space"
    );
    alerting.notify_space(tx, (&name, space), AlertKind::StartFailed, message)
}

impl Agents {
    /// Fail each launch of `unadmittable`, which the machine's limits never
    /// admit, as a failed start fails. Requires the queue gate.
    pub(super) async fn fail_unadmittable(
        &self,
        daemon: &dyn Daemon,
        unadmittable: &[(QueueEntryId, Unadmittable)],
    ) -> Result<()> {
        for (id, never) in unadmittable {
            let (entry, error) = (id.clone(), never.error());
            let (records, alerting) = (self.records.clone(), self.alerting().await);
            let follow_ups = (self.store)
                .write(move |tx| {
                    let moving = records.spaces().moving_spaces(&tx.state());
                    let ended = end_waiting(tx, &entry, error, &moving)?;
                    failure(tx, &alerting, &entry, ended, error)
                })
                .await?;
            self.follow_up(daemon, follow_ups).await;
        }
        Ok(())
    }

    /// Queue the failed launch `id` again exactly as it was, under a new
    /// entry, and start it as `start` says, returning its entry as it waits
    /// or starts.
    pub async fn retry_failed_launch(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
        start: RetryStart,
    ) -> Result<QueueEntry> {
        let _gate = self.claim_admission().await?;
        let (owned, records, removals) =
            (id.to_owned(), self.records.clone(), self.removals.clone());
        let (entry, follow_ups) = (self.store)
            .write(move |tx| requeue(tx, &owned, &*records, &*removals))
            .await?;
        // The pass it wakes waits for the gate, so none admits it before
        // it starts as asked.
        self.follow_up(daemon, follow_ups).await;
        match start {
            RetryStart::Queued => {}
            RetryStart::Now => {
                let waiting = self
                    .waiting_entry(daemon, entry.as_str(), Caller::root(), "")
                    .await?;
                return self.start_waiting(daemon, waiting, false).await;
            }
            RetryStart::Here => self.agent_queue.keep_for_attach(&entry),
        }
        let entries = self.queue_entries(daemon).await?;
        (entries.into_iter())
            .find(|queued| queued.id == entry)
            .context("the restored launch left the queue at once")
    }

    /// Set the launches waiting to start the agent of `space`, which leaves
    /// this machine, aside as its failed launch, as [`set_waiting_aside`]
    /// says.
    pub async fn set_launch_aside(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
    ) -> Result<()> {
        let _gate = self.claim_admission().await?;
        let space = space.clone();
        let set_aside = move |tx: &Write<'_>| Ok(((), set_waiting_aside(tx, &space)?));
        self.write_saved(daemon, set_aside).await
    }

    /// Keep `kept`, the launch the removal record of `space` kept, as
    /// [`keep_carried`] says, for the daemon to start detached.
    pub async fn keep_carried_launch(&self, space: &SpaceId, kept: KeptLaunch) -> Result<()> {
        let env = crate::terminal::detached_start_environment(None, self.config.inherited());
        let space = space.clone();
        (self.store)
            .write(move |tx| keep_carried(tx, &space, &kept, env))
            .await
    }

    /// The failed launch of the space `space`, if it has one.
    pub async fn failed_launch_of(&self, space: &SpaceId) -> Result<Option<QueueEntry>> {
        let entries = entries(&self.store.state())?;
        Ok((entries.into_iter()).find(|entry| entry.space() == Some(space)))
    }

    /// Drop the failed launch `id`, returning whether one was there.
    pub async fn drop_failed_launch(&self, id: &QueueEntryId) -> Result<bool> {
        let id = id.to_owned();
        (self.store)
            .write(move |tx| Ok(stored::forget(tx, &id)))
            .await
    }

    /// Tell the starter of `space`, whose launch failed with `error`, the
    /// agent of the nearest space above it with one, or else the user,
    /// naming what starts its agent again and what removes it.
    pub async fn tell_launch_failed(&self, daemon: &dyn Daemon, space: &SpaceId, error: &str) {
        let (space, error, alerting) = (space.clone(), error.to_owned(), self.alerting().await);
        let told = (self.store)
            .write(move |tx| launch_failed(tx, &alerting, &space, &error))
            .await;
        match told {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => crate::log!("failed launch not told: {error:#}"),
        }
    }
}

pub(crate) mod stored;

#[cfg(test)]
mod tests;
