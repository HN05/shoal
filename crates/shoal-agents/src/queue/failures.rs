//! Launches whose start failed. Each stays on its space as a failed entry until
//! `shoal resume` queues it again, a new launch replaces it or the space goes.
use shoal_daemon_base::callers::Caller;
use shoal_selectors::Selector;
use shoal_store::Write;
use shoal_store::records::Json;
use std::collections::HashSet;

use anyhow::{Context as _, Result};
use rusqlite::{OptionalExtension, params};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::progress::Blocker;
use shoal_protocol::protocol::RetryStart;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use super::limits::Unadmittable;
use super::store::{
    Awaits, Launch, LaunchRequest, Planned, PlannedFields, insert_launch,
    plans::{FailedEnv, FailedIssueLabels, FailedPlan, FailedSource},
    record,
    record::StoredQueued,
};
use crate::Agents;
use crate::agent::Agent;
use crate::config::modes::ModeName;
use crate::daemon::Daemon;
use crate::daemon::{Records, Removals};
use crate::follow_ups::FollowUps;
use crate::forge::items::reference::ItemRef;
use crate::model::KeptLaunch;
use crate::model::QueueEntry;
use crate::model::QueuedStart;
use crate::state::QueueKind;
use crate::state::QueueState;
use crate::time::UnixTime;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::alerts::AlertKind;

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
    end_launch(tx, id, QueueState::Starting, Ended::Failed(error))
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
    if super::dispatch::entry_space_moving(tx, id, moving)? {
        return Ok((None, FollowUps::default()));
    }
    end_launch(tx, id, QueueState::Queued, Ended::Failed(error))
}

/// End the entry `id` in `state` as `ended` says, as [`end_start`] says.
fn end_launch(
    tx: &Write<'_>,
    id: &QueueEntryId,
    expected: QueueState,
    ended: Ended<'_>,
) -> Result<(Option<Failed>, FollowUps)> {
    let found: Option<(SpaceName, QueueState, Option<SpaceId>)> = tx
        .query_row(
            "SELECT (SELECT record FROM queue_entries WHERE entry_id=agent_queue.id) AS record,state,space_id FROM agent_queue WHERE id=?1",
            [id],
            |row| Ok((record::of(row)?.name, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((name, state, space)) = found else {
        return Ok((None, FollowUps::default()));
    };
    anyhow::ensure!(state == expected, "queue entry is no longer {expected}");
    let kept = match &space {
        Some(space) => keep(tx, id, space, ended)?,
        None => false,
    };
    super::store::delete_entries(
        tx,
        "DELETE FROM agent_queue WHERE id=?1 RETURNING execution_id",
        [id],
    )?;
    let failed = Failed { name, space, kept };
    Ok((Some(failed), FollowUps::wake_queue()))
}

/// Keep the launch `id` as the failed launch, as `ended` says, of `space`,
/// the space it starts its agent in, replacing the one it had, returning
/// whether that space is recorded.
fn keep(tx: &Write<'_>, id: &QueueEntryId, space: &SpaceId, ended: Ended<'_>) -> Result<bool> {
    if shoal_store::spaces::facts(tx, space)?.is_none() {
        return Ok(false);
    }
    let Some(StoredQueued::Launch(launch)) = record::get(tx, id)? else {
        return Ok(false);
    };
    let (repository, scope): (Option<RepositoryId>, Option<SpaceId>) = tx.query_row(
        "SELECT repository_id,scope_space_id FROM agent_queue WHERE id=?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let failure = Failure {
        id,
        space,
        repository,
        scope,
        name: launch.entry.name.clone(),
        created_at: launch.entry.created_at,
        env: launch.env.clone(),
        priority: launch.priority,
        blockers: Vec::new(),
        ended,
    };
    insert(tx, failure, launch.planned())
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
    let facts = shoal_store::spaces::facts(tx, space)?
        .with_context(|| format!("space {space} was removed"))?;
    replace(tx, space)?;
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
        blockers: kept.blockers.clone(),
        ended,
    };
    insert(tx, failure, Planned::of(&kept.start))?;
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
    blockers: Vec<ItemRef>,
    ended: Ended<'a>,
}

/// Record `failure`, whose launch plans `planned`, replacing the failed
/// launch of the same ID, returning whether it took.
fn insert(tx: &Write<'_>, failure: Failure<'_>, planned: Planned) -> Result<bool> {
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
        blockers: failure.blockers,
        failed_at: UnixTime::now(),
    };
    let kept = tx.execute(
        "INSERT OR REPLACE INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,
            narrowing,priority,source,record)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            failure.id,
            failure.space,
            failure.repository,
            Json::<FailedIssueLabels>::new(issue_labels),
            Json::<FailedPlan>::new(plan),
            Json::<FailedEnv>::new(failure.env),
            (!narrowing.is_empty()).then(|| Json::<FailedNarrowing>::new(narrowing)),
            failure.priority,
            source.map(Json::<FailedSource>::new),
            Json::<FailureRecord>::new(record)
        ],
    )?;
    Ok(kept == 1)
}

/// Give the failed launch `id` the permissions whose keys `given` sets,
/// refusing one no longer failed.
pub fn give(
    tx: &Write<'_>,
    id: &QueueEntryId,
    given: std::collections::BTreeMap<String, String>,
) -> Result<()> {
    let column = (!given.is_empty()).then(|| Json::<FailedNarrowing>::new(given));
    let updated = tx.execute(
        "UPDATE failed_launches SET narrowing=?2 WHERE id=?1",
        params![id, column],
    )?;
    anyhow::ensure!(updated == 1, "{id} no longer waits to be restored");
    Ok(())
}

/// Set each launch that waits in the queue to start the agent of `space`,
/// which leaves this machine, aside as that space's failed launch: no boot
/// here starts it, and `shoal resume` queues it again if the space stays.
fn set_waiting_aside(tx: &Write<'_>, space: &SpaceId) -> Result<FollowUps> {
    let waiting: Vec<QueueEntryId> = tx
        .prepare("SELECT id FROM agent_queue WHERE space_id=?1 AND kind=?2 AND state=?3")?
        .query_map(
            params![space, QueueKind::Launch, QueueState::Queued],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?;
    let mut follow_ups = FollowUps::default();
    for id in waiting {
        let left = Ended::SetAside(SetAside::Left);
        let (_, ended) = end_launch(tx, &id, QueueState::Queued, left)?;
        follow_ups = follow_ups.and(ended);
    }
    Ok(follow_ups)
}

/// Drop the failed launch of `space`, which a new launch there replaces.
pub fn replace(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute("DELETE FROM failed_launches WHERE space_id=?1", [space])?;
    Ok(())
}

shoal_store::stored_record! {
    /// What a failed launch keeps beside the columns of the start it plans.
    pub FailureRecord(StoredFailure) in failed_launches.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredFailure {
            name: "fix-login".into(),
            agent: "claude".into(),
            created_at: UnixTime::from_seconds(1_795_721_037),
            mode: Some("worker".into()),
            issue_title: Some("Fix the login".into()),
            scope: Some("coordinator".into()),
            error: SetAside::Left.error().into(),
            set_aside: Some(SetAside::Left),
            blockers: Vec::new(),
            failed_at: UnixTime::from_seconds(1_795_721_040),
        },
        StoredFailure {
            name: "fix-login".into(),
            agent: "claude".into(),
            created_at: UnixTime::from_seconds(1_795_721_037),
            mode: None,
            issue_title: None,
            scope: None,
            error: "setup failed".into(),
            set_aside: None,
            blockers: Vec::new(),
            failed_at: UnixTime::from_seconds(1_795_721_040),
        },
        StoredFailure {
            name: "fix-login".into(),
            agent: "claude".into(),
            created_at: UnixTime::from_seconds(1_795_721_037),
            mode: None,
            issue_title: None,
            scope: None,
            error: SetAside::Restored.error().into(),
            set_aside: Some(SetAside::Restored),
            blockers: vec!["https://forge.example/team/repo/pulls/4".parse().unwrap()],
            failed_at: UnixTime::from_seconds(1_795_721_040),
        },
    ];
}

shoal_store::stored_record! {
    /// The permissions a failed launch was given, by key.
    pub FailedNarrowing(std::collections::BTreeMap<String, String>) in failed_launches.narrowing;
    schema = crate::SCHEMA;
    samples = vec![
        [("merge".to_owned(), "gate".to_owned()), ("push".to_owned(), "propose".to_owned())].into(),
        [("control_any_space".to_owned(), "propose".to_owned())].into(),
    ];
}

/// What a failed launch's row keeps in its record.
#[derive(Serialize, Deserialize, JsonSchema)]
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
    /// The URLs of the issues, PRs and CI runs a launch that never failed
    /// waited for, which its resume waits for again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blockers: Vec<ItemRef>,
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

/// The failed launch `row` records, as a failed entry with its error.
fn failed_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<(StoredFailure, QueueEntry)> {
    let failure = row.get::<_, Json<FailureRecord>>("record")?.into_inner();
    let entry = QueueEntry {
        id: row.get("id")?,
        kind: QueueKind::Launch,
        repository_id: row.get("repository_id")?,
        name: failure.name.clone(),
        agent: failure.agent.clone(),
        mode: failure.mode.clone(),
        narrowing: shoal_store::narrowing(row, "narrowing")?,
        issue_title: failure.issue_title.clone(),
        state: QueueState::Failed,
        position: None,
        created_at: failure.created_at,
        space_id: row.get("space_id")?,
        execution: None,
        queued_by: failure.scope.clone(),
        blockers: Vec::new(),
        waits_for_update: false,
        job: None,
        command: None,
        held_by: None,
        estimate: None,
        rank: None,
        error: Some(failure.error.clone()),
    };
    Ok((failure, entry))
}

/// Every failed launch of a recorded space as a failed entry with its
/// error, the oldest failure first.
pub fn entries(db: &rusqlite::Connection) -> Result<Vec<QueueEntry>> {
    let recorded: HashSet<SpaceId> = (shoal_store::spaces::all_facts(db)?.into_iter())
        .map(|space| space.id)
        .collect();
    let mut failed = db
        .prepare("SELECT id,repository_id,narrowing,space_id,record FROM failed_launches")?
        .query_map([], failed_entry)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    failed.sort_by(|(a, a_entry), (b, b_entry)| {
        (a.failed_at, &a_entry.id).cmp(&(b.failed_at, &b_entry.id))
    });
    Ok((failed.into_iter())
        .map(|(_, entry)| entry)
        .filter(|entry| (entry.space_id.as_ref()).is_some_and(|space| recorded.contains(space)))
        .collect())
}

/// Queue the failed launch `id` again as it was, behind the work already
/// waiting, returning its space and its new entry's ID. A new ID keeps what
/// the failed start's worker sends later, such as its failure, from
/// reaching the new start.
fn requeue(
    tx: &Write<'_>,
    id: &QueueEntryId,
    records: &dyn Records,
    removals: &dyn Removals,
) -> Result<(SpaceId, QueueEntryId, FollowUps)> {
    let space: SpaceId = tx
        .query_row(
            "SELECT space_id FROM failed_launches WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .context("the launch no longer waits to be restored")?;
    (shoal_store::spaces::facts(tx, &space)?)
        .context("the launch no longer waits to be restored")?;
    let launch = Launch {
        id: QueueEntryId::generate(),
        ..tx.query_row(
            "SELECT * FROM failed_launches WHERE id=?1",
            [id],
            failed_launch,
        )?
    };
    insert_launch(tx, records, removals, &launch)?;
    Ok((space, launch.id, FollowUps::wake_queue()))
}

/// The launch the failed launch `row` keeps, waiting in the queue again.
fn failed_launch(row: &rusqlite::Row<'_>) -> rusqlite::Result<Launch> {
    let (failure, start) = failed_start(row)?;
    let request = LaunchRequest {
        start,
        name: failure.name,
        env: row.get::<_, Json<FailedEnv>>("env")?.into_inner(),
        blockers: failure.blockers.into_iter().map(Blocker::from).collect(),
        priority: row.get("priority")?,
    };
    Ok(Launch {
        id: row.get("id")?,
        repository: row.get("repository_id")?,
        request,
        state: QueueState::Queued,
        space: Some(row.get("space_id")?),
        scope: failure.scope,
        awaits: Awaits::FailedSetup,
    })
}

/// The failed launch of `space`, with the start it plans.
pub fn failed_launch_of_space(
    db: &rusqlite::Connection,
    space: &SpaceId,
) -> Result<Option<super::kept_launches::Failed>> {
    let mut statement = db.prepare("SELECT * FROM failed_launches WHERE space_id=?1")?;
    let found = statement
        .query_row([space], |row| {
            Ok((failed_start(row)?, row.get("priority")?))
        })
        .optional()?;
    Ok(found.map(
        |((failure, start), priority)| super::kept_launches::Failed {
            start,
            error: failure.error,
            set_aside: failure.set_aside.is_some(),
            blockers: failure.blockers,
            priority,
        },
    ))
}

/// What the failed launch `row` records, with the start it plans.
fn failed_start(row: &rusqlite::Row<'_>) -> rusqlite::Result<(StoredFailure, QueuedStart)> {
    let failure = row.get::<_, Json<FailureRecord>>("record")?.into_inner();
    let planned = Planned {
        fields: failure.planned(),
        plan: row.get::<_, Json<FailedPlan>>("plan")?.into_inner(),
        narrowing: (row.get::<_, Option<Json<FailedNarrowing>>>("narrowing")?)
            .map(Json::into_inner)
            .unwrap_or_default(),
        issue_labels: (row.get::<_, Option<Json<FailedIssueLabels>>>("issue_labels")?)
            .map(Json::into_inner)
            .unwrap_or_default(),
        source: (row.get::<_, Option<Json<FailedSource>>>("source")?).map(Json::into_inner),
    };
    let start = planned.start().map_err(|error| {
        let index = row.as_ref().column_index("plan").unwrap_or_default();
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })?;
    Ok((failure, start))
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
            let records = self.records.clone();
            let (failed, follow_ups) = (self.store)
                .write(move |tx| {
                    let moving = records.spaces().moving_spaces(&tx.state());
                    end_waiting(tx, &entry, error, &moving)
                })
                .await?;
            self.follow_up(follow_ups);
            if let Some(failed) = failed {
                self.tell_failed(daemon, id, &failed, error).await;
            }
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
        let (space, entry, follow_ups) = (self.store)
            .write(move |tx| requeue(tx, &owned, &*records, &*removals))
            .await?;
        daemon.links().settle_agent(&space);
        // The pass it wakes waits for the gate, so none admits it before
        // it starts as asked.
        self.follow_up(follow_ups);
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
    pub async fn set_launch_aside(&self, space: &SpaceId) -> Result<()> {
        let _gate = self.claim_admission().await?;
        let space = space.clone();
        let set_aside = move |tx: &Write<'_>| Ok(((), set_waiting_aside(tx, &space)?));
        self.write_saved(set_aside).await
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
        let entries = self.store.read(|db| entries(db)).await?;
        Ok((entries.into_iter()).find(|entry| entry.space() == Some(space)))
    }

    /// Drop the failed launch `id`, returning whether one was there.
    pub async fn drop_failed_launch(&self, id: &QueueEntryId) -> Result<bool> {
        let id = id.to_owned();
        (self.store)
            .write(move |tx| Ok(tx.execute("DELETE FROM failed_launches WHERE id=?1", [id])? == 1))
            .await
    }

    /// Tell the starter of `space`, whose launch failed with `error`, the
    /// agent of the nearest space above it with one, or else the user,
    /// naming what starts its agent again and what removes it.
    pub async fn tell_launch_failed(&self, daemon: &dyn Daemon, space: &SpaceId, error: &str) {
        let Ok(space) = daemon.spaces().space(&SpaceSelector::id(space)).await else {
            return;
        };
        let (name, number) = (&space.name, space.number);
        let message = format!(
            "{name} did not start: {error}; `shoal resume {number}` starts its agent again, and `shoal rm {number}` removes the space",
            number = Selector::from(number)
        );
        (daemon
            .alerts()
            .notify_space(name, &space.id, AlertKind::StartFailed, message))
        .await;
    }
}

#[cfg(test)]
mod tests;
