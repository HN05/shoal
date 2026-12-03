//! Review rows, each operation in the caller's connection or transaction.
use anyhow::{Result, anyhow, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::transitions::{Tied, Transition};

use records::{ReviewRecord, StoredReview};

use crate::{
    agent::{Agent, ModelChoice},
    daemon::Records,
    reviews::{
        Author, FailureReason, Posted, Review, ReviewId, ReviewState, ReviewStatus, ReviewTarget,
        Verdict,
    },
};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::threads::{Sender, ThreadSpace};
use shoal_protocol::{space_names::SpaceName, time::UnixTime};

mod records;
pub(crate) mod reopens;
mod select;
mod target;

shoal_store::lifecycle! {
    /// Where a review stands: Shoal's from queued to its end, which a stop
    /// may queue again, or a written one from pending to its end.
    pub ReviewLifecycle(ReviewState) in reviews.state by id: ReviewId {
        Queued => Running, Failed, Cancelled;
        Running => Queued, Finished, Failed, Cancelled;
        Pending => Finished, Cancelled;
    }
    schema = crate::SCHEMA;
}

/// Refuse the request whose move of review `id` found it `moved`
/// elsewhere, naming the state it holds.
pub(crate) fn ensure_moved(id: ReviewId, moved: Transition<ReviewState>) -> Result<()> {
    match moved {
        Transition::Moved => Ok(()),
        Transition::Stale(state) => Err(refusal(id, Some(state))),
        Transition::Gone => Err(refusal(id, None)),
    }
}

/// The refusal of a request that review `id` no longer takes, as it holds
/// `state`, or none once it is gone.
pub(crate) fn refusal(id: ReviewId, state: Option<ReviewState>) -> anyhow::Error {
    match state {
        Some(state) => anyhow!("review {id} is {state}"),
        None => anyhow!("review {id} is gone"),
    }
}

/// What queueing a review found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Queued {
    /// A new review.
    New(ReviewId),
    /// The workspace's review that was already queued.
    Existing(ReviewId),
}

impl Queued {
    pub fn id(self) -> ReviewId {
        match self {
            Self::New(id) | Self::Existing(id) => id,
        }
    }
}

/// Queue a review of the workspace, or return the one already queued; a
/// running review refuses another.
pub fn queue(
    db: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    agent: &Agent,
    model: &ModelChoice,
    now: UnixTime,
) -> Result<Queued> {
    if let Some((id, state)) = active(db, workspace_id)? {
        ensure!(
            state == ReviewState::Queued,
            "review {id} of this workspace is running; wait for it with shoal watch review {id} \
             or stop it with shoal review cancel {id}"
        );
        return Ok(Queued::Existing(id));
    }
    let opener = Opener::Shoal { agent, model };
    let id = insert(db, workspace_id, target, &opener, ReviewState::Queued, now)?;
    Ok(Queued::New(id))
}

/// Who opens a new review.
pub(crate) enum Opener<'a> {
    /// Shoal, whose reviewer runs `agent` with `model`.
    Shoal {
        agent: &'a Agent,
        model: &'a ModelChoice,
    },
    User,
    Space(&'a SpaceId),
}

/// Record a new review of `target` in the workspace `workspace_id`, which
/// `opener` opens in `state`.
pub(crate) fn insert(
    db: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    opener: &Opener,
    state: ReviewState,
    now: UnixTime,
) -> Result<ReviewId> {
    let target = target::column(target);
    let root = SpaceId::root();
    let (sender, opener_id, agent, model) = match opener {
        Opener::Shoal { agent, model } => (
            Sender::Shoal,
            None,
            Some(*agent),
            records::model_column(model),
        ),
        Opener::User => (Sender::User, Some(&root), None, None),
        Opener::Space(id) => (Sender::Space, Some(*id), None, None),
    };
    db.execute(
        "INSERT INTO reviews(workspace_id,target,opener,opener_id,agent,model,state,record)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            workspace_id,
            target,
            sender,
            opener_id,
            agent,
            model,
            state,
            Json::<ReviewRecord>::new(StoredReview::new(now))
        ],
    )?;
    Ok(ReviewId(db.last_insert_rowid()))
}

/// The workspace's queued or running review.
pub fn active(db: &Connection, workspace_id: &SpaceId) -> Result<Option<(ReviewId, ReviewState)>> {
    Ok(db
        .query_row(
            "SELECT id,state FROM reviews WHERE workspace_id=?1 AND state IN (?2,?3)",
            params![workspace_id, ReviewState::Queued, ReviewState::Running],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// The queued or running reviews of the repository's workspaces.
pub fn active_in(
    db: &Connection,
    records: &dyn Records,
    repository_id: &RepositoryId,
) -> Result<Vec<ReviewId>> {
    let workspaces = records.spaces().workspaces(db, Some(repository_id))?;
    Ok(db
        .prepare(
            "SELECT id FROM reviews WHERE workspace_id IN (SELECT value FROM json_each(?1))
                AND state IN (?2,?3)",
        )?
        .query_map(
            params![
                serde_json::to_string(&workspaces)?,
                ReviewState::Queued,
                ReviewState::Running
            ],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?)
}

/// Every queued review, oldest first.
pub fn queued(db: &Connection) -> Result<Vec<ReviewId>> {
    Ok(db
        .prepare("SELECT id FROM reviews WHERE state=?1 ORDER BY id")?
        .query_map([ReviewState::Queued], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Queue again the reviews a daemon stop interrupted, which start over,
/// except those in `kept`, whose runs could not be cleaned up.
pub fn requeue_running(db: &Write<'_>, kept: &[ReviewId]) -> Result<usize> {
    let mut requeued = 0;
    for id in running(db)? {
        if !kept.contains(&id) && requeue(db, id, false)? == Transition::Moved {
            requeued += 1;
        }
    }
    Ok(requeued)
}

/// Fail the active reviews among `kept`, whose runs a restart could not
/// remove, and queue the other running reviews again, dropping what each
/// running review's run wrote; returns the reviews it failed and how many
/// it queued.
pub fn settle_interrupted(
    tx: &Write<'_>,
    records: &dyn Records,
    kept: &[ReviewId],
    now: UnixTime,
) -> Result<(Vec<ReviewId>, usize)> {
    for id in running(tx)? {
        drop_run_writes(tx, records, id)?;
    }
    let mut failed = Vec::new();
    let active = [ReviewState::Queued, ReviewState::Running];
    for id in kept {
        let reason = FailureReason::ExecutionFailed;
        // One that ended was delivered then.
        if fail(tx, *id, &active, None, reason, now)? == Transition::Moved {
            failed.push(*id);
        }
    }
    Ok((failed, requeue_running(tx, kept)?))
}

/// Queue running review `id` again after its run was stopped, by
/// protection to wait for healthy readings when `waits_for_recovery`, else
/// by the machine's sleep.
pub fn requeue(
    db: &Write<'_>,
    id: ReviewId,
    waits_for_recovery: bool,
) -> Result<Transition<ReviewState>> {
    let moved = ReviewLifecycle::transition(db, &id, &[ReviewState::Running], ReviewState::Queued)?;
    if moved == Transition::Moved {
        change_record(db, id, |record| {
            record.head = None;
            record.base = None;
            record.started_at = None;
            record.reviewer = None;
            record.waits_for_recovery = waits_for_recovery;
        })?;
    }
    Ok(moved)
}

/// Whether queued review `id` waits for healthy readings, as one protection
/// stopped does until it starts again.
pub fn waits_for_recovery(db: &Connection, id: ReviewId) -> Result<bool> {
    Ok(record(db, id)?.is_some_and(|record| record.waits_for_recovery))
}

/// The record of review `id`, none once it is gone.
fn record(db: &Connection, id: ReviewId) -> Result<Option<StoredReview>> {
    let record = db
        .query_row("SELECT record FROM reviews WHERE id=?1", [id], |row| {
            row.get::<_, Json<ReviewRecord>>(0)
        })
        .optional()?;
    Ok(record.map(Json::into_inner))
}

/// Make `change` to the record of review `id`, while it exists.
pub(crate) fn change_record(
    db: &Write<'_>,
    id: ReviewId,
    change: impl FnOnce(&mut StoredReview),
) -> Result<()> {
    let Some(mut record) = record(db, id)? else {
        return Ok(());
    };
    change(&mut record);
    db.execute(
        "UPDATE reviews SET record=?2 WHERE id=?1",
        params![id, Json::<ReviewRecord>::new(record)],
    )?;
    Ok(())
}

/// The state of review `id`, none once it is gone.
pub fn state(db: &Connection, id: ReviewId) -> Result<Option<ReviewState>> {
    Ok(db
        .query_row("SELECT state FROM reviews WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
}

/// The reviews that are running.
pub fn running(db: &Connection) -> Result<Vec<ReviewId>> {
    Ok(db
        .prepare("SELECT id FROM reviews WHERE state=?1 ORDER BY id")?
        .query_map([ReviewState::Running], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Move a queued review to running at `head`.
pub fn start(
    db: &Write<'_>,
    id: ReviewId,
    head: &CommitId,
    base: &CommitId,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved = ReviewLifecycle::transition(db, &id, &[ReviewState::Queued], ReviewState::Running)?;
    if moved == Transition::Moved {
        change_record(db, id, |record| {
            record.head = Some(head.clone());
            record.base = Some(base.clone());
            record.started_at = Some(now);
            record.waits_for_recovery = false;
        })?;
    }
    Ok(moved)
}

/// Record that `agent` reviews running review `id` now.
pub fn attempt(db: &Write<'_>, id: ReviewId, agent: &Agent) -> Result<()> {
    if state(db, id)? == Some(ReviewState::Running) {
        change_record(db, id, |record| record.reviewer = Some(agent.clone()))?;
    }
    Ok(())
}

/// What a review submitted with `comments` says: it approves when its
/// writer says so, else asks for changes when it comments, else only
/// comments.
pub(crate) fn verdict(approve: bool, comments: usize) -> Verdict {
    match (approve, comments) {
        (true, _) => Verdict::Approve,
        (false, 0) => Verdict::Comment,
        (false, _) => Verdict::RequestChanges,
    }
}

/// Finish running review `id` as its reviewer submitted it, with `summary`
/// and the verdict its threads give, at the commits its run recorded:
/// post the reopens it held and let its threads post as any thread does.
pub fn submit_run(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    workspace: &SpaceId,
    summary: Option<&str>,
    approve: bool,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved =
        ReviewLifecycle::transition(tx, &id, &[ReviewState::Running], ReviewState::Finished)?;
    if moved != Transition::Moved {
        return Ok(moved);
    }
    let comments = records.threads().review_threads(tx, id)?.len();
    record_submit(tx, id, summary, verdict(approve, comments), now)?;
    reopens::post_held(tx, records, id, workspace)?;
    records.threads().release_review_threads(tx, id)?;
    Ok(moved)
}

/// Record the `summary` and `verdict` of review `id`, which its submit
/// finished at `now`.
fn record_submit(
    tx: &Write<'_>,
    id: ReviewId,
    summary: Option<&str>,
    verdict: Verdict,
    now: UnixTime,
) -> Result<()> {
    tx.execute(
        "UPDATE reviews SET verdict=?2 WHERE id=?1",
        params![id, verdict],
    )?;
    change_record(tx, id, |record| {
        record.summary = summary.map(str::to_owned);
        record.ended_at = Some(now);
    })
}

/// Drop what the run of Shoal's review `id` wrote while the review has not
/// finished: the threads it opened and the reopens it held, before the
/// review fails, its fallback runs or it runs again; whether it did.
pub fn drop_run_writes(tx: &Write<'_>, records: &dyn Records, id: ReviewId) -> Result<bool> {
    let unfinished: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM reviews WHERE id=?1 AND opener='shoal' AND state<>?2)",
        params![id, ReviewState::Finished],
        |row| row.get(0),
    )?;
    if unfinished {
        records.threads().drop_review_threads(tx, id)?;
        reopens::drop_all(tx, id)?;
    }
    Ok(unfinished)
}

/// The session the latest earlier review of review `id`'s workspace and PR,
/// or of the workspace alone, recorded, with the agent that reported it.
pub fn session(db: &Connection, id: ReviewId) -> Result<Option<(Agent, AgentSessionId)>> {
    let found = subject_session(db, id, select::Reviews::Earlier)?;
    Ok(found.map(|(_, agent, session)| (agent, session)))
}

/// The session the latest review of review `id`'s workspace and PR, or of
/// the workspace alone, this one included, recorded: the review that holds
/// it, and the agent that reported it.
pub fn latest_session(
    db: &Connection,
    id: ReviewId,
) -> Result<Option<(ReviewId, Agent, AgentSessionId)>> {
    subject_session(db, id, select::Reviews::All)
}

/// The session the latest of `which` reviews of review `id`'s subject
/// recorded, with that review and the agent that reported it.
fn subject_session(
    db: &Connection,
    id: ReviewId,
    which: select::Reviews,
) -> Result<Option<(ReviewId, Agent, AgentSessionId)>> {
    let rows = db
        .prepare(
            "SELECT reviews.id,reviews.target,reviews.record FROM reviews
                JOIN reviews this ON this.workspace_id=reviews.workspace_id WHERE this.id=?1",
        )?
        .query_map([id], |row| {
            Ok(select::Row {
                id: row.get(0)?,
                target: target::read(row.get(1)?),
                record: row.get::<_, Json<ReviewRecord>>(2)?.into_inner(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(select::latest_session(rows, id, which))
}

/// Record that review `id`'s session went on as `session`, which later
/// reviews of its subject continue.
pub fn continue_session(db: &Write<'_>, id: ReviewId, session: &AgentSessionId) -> Result<()> {
    change_record(db, id, |record| record.session = Some(session.clone()))
}

/// End review `id`, while it is in one of `from`, as failed for `reason`.
pub fn fail(
    db: &Write<'_>,
    id: ReviewId,
    from: &[ReviewState],
    reviewer: Option<&Agent>,
    reason: FailureReason,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let failure: Tied<'_> = ("failure", &reason);
    let moved = ReviewLifecycle::transition_with(db, &id, from, ReviewState::Failed, &[failure])?;
    if moved == Transition::Moved {
        change_record(db, id, |record| {
            record.reviewer = reviewer.cloned();
            record.ended_at = Some(now);
        })?;
    }
    Ok(moved)
}

/// Cancel Shoal's queued or running review `id` for a process of workspace
/// `by`, if one asked.
pub fn cancel(
    db: &Write<'_>,
    id: ReviewId,
    by: Option<&SpaceId>,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let from = [ReviewState::Queued, ReviewState::Running];
    let moved = ReviewLifecycle::transition(db, &id, &from, ReviewState::Cancelled)?;
    if moved == Transition::Moved {
        change_record(db, id, |record| {
            record.cancelled_by = by.cloned();
            record.ended_at = Some(now);
        })?;
    }
    Ok(moved)
}

/// The workspace whose process cancelled the review.
pub fn cancelled_by(db: &Connection, id: ReviewId) -> Result<Option<SpaceId>> {
    Ok(record(db, id)?.and_then(|record| record.cancelled_by))
}

pub fn set_posted(db: &Write<'_>, id: ReviewId, posted: &Posted) -> Result<()> {
    db.execute(
        "UPDATE reviews SET posted=?2 WHERE id=?1",
        params![id, records::posted_column(posted)],
    )?;
    Ok(())
}

const COLUMNS: &str =
    "id,workspace_id,target,agent,state,failure,verdict,posted,model,opener,opener_id,record";

/// Review `id` with its threads.
pub fn load(db: &Connection, records: &dyn Records, id: ReviewId) -> Result<Option<Review>> {
    load_record(db, records, id)?
        .map(|review| with_threads(db, records, review))
        .transpose()
}

/// Review `id` without its threads, while its workspace exists.
fn load_record(db: &Connection, records: &dyn Records, id: ReviewId) -> Result<Option<Review>> {
    let review = db
        .prepare_cached(&format!("SELECT {COLUMNS} FROM reviews WHERE id=?1"))?
        .query_row([id], review)
        .optional()?;
    Ok(review
        .map(|review| named(db, records, review))
        .transpose()?
        .flatten())
}

/// `review` with its workspace's name, and the number and name of the
/// space that wrote it, or none once the workspace is gone.
fn named(db: &Connection, records: &dyn Records, mut review: Review) -> Result<Option<Review>> {
    let Some(name) = records.spaces().space_name(db, &review.workspace_id)? else {
        return Ok(None);
    };
    review.workspace = name;
    if let Author::Space { space } = &mut review.author {
        *space = records.spaces().thread_space(db, &space.id)?;
    }
    Ok(Some(review))
}

/// The reviews of the workspaces `ids`, newest first.
pub fn list(db: &Connection, records: &dyn Records, ids: &[SpaceId]) -> Result<Vec<Review>> {
    let reviews = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM reviews
                WHERE workspace_id IN (SELECT value FROM json_each(?1)) ORDER BY id DESC"
        ))?
        .query_map([serde_json::to_string(ids)?], review)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut listed = Vec::new();
    for review in reviews {
        if let Some(review) = named(db, records, review)? {
            listed.push(with_threads(db, records, review)?);
        }
    }
    Ok(listed)
}

/// The finished reviews of commit `head`, oldest first: until each
/// resolves its threads, no other review of the commit opens a gate.
pub fn finished_all_at(
    db: &Connection,
    records: &dyn Records,
    workspace_id: &SpaceId,
    head: &CommitId,
) -> Result<Vec<Review>> {
    let finished = records_where(
        db,
        "workspace_id=?1 AND state=?2 ORDER BY id",
        params![workspace_id, ReviewState::Finished],
    )?;
    (select::at_head(finished, head).into_iter())
        .filter_map(|id| load(db, records, id).transpose())
        .collect()
}

/// The workspace's newest finished review of commit `head` that judges it:
/// any of Shoal's, or one its writer submitted with comments or approving
/// the work, so a review that only comments never decides a gate.
pub fn finished_at(
    db: &Connection,
    records: &dyn Records,
    workspace_id: &SpaceId,
    head: &CommitId,
) -> Result<Option<Review>> {
    let judging = records_where(
        db,
        "workspace_id=?1 AND state=?2 AND (opener='shoal' OR verdict IS NOT 'comment') ORDER BY id",
        params![workspace_id, ReviewState::Finished],
    )?;
    match select::at_head(judging, head).last().copied() {
        Some(id) => load(db, records, id),
        None => Ok(None),
    }
}

/// The ID and record of each review `condition` names, in its order.
fn records_where(
    db: &Connection,
    condition: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<(ReviewId, StoredReview)>> {
    Ok(db
        .prepare(&format!("SELECT id,record FROM reviews WHERE {condition}"))?
        .query_map(params, |row| {
            Ok((
                row.get(0)?,
                row.get::<_, Json<ReviewRecord>>(1)?.into_inner(),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The workspace's newest review but a pending one.
pub fn latest(
    db: &Connection,
    records: &dyn Records,
    workspace_id: &SpaceId,
) -> Result<Option<Review>> {
    match latest_id(db, workspace_id)? {
        Some(id) => load(db, records, id),
        None => Ok(None),
    }
}

/// The workspace's newest review but a pending one, as lists show it.
pub fn latest_status(
    db: &Connection,
    records: &dyn Records,
    workspace_id: &SpaceId,
) -> Result<Option<ReviewStatus>> {
    let review = latest(db, records, workspace_id)?;
    Ok(review.as_ref().map(ReviewStatus::from))
}

/// The workspace's newest review but a pending one, which is its writer's
/// until submitted.
fn latest_id(db: &Connection, workspace_id: &SpaceId) -> Result<Option<ReviewId>> {
    Ok(db
        .prepare_cached("SELECT MAX(id) FROM reviews WHERE workspace_id=?1 AND state IS NOT ?2")?
        .query_row(params![workspace_id, ReviewState::Pending], |row| {
            row.get(0)
        })?)
}

/// The workspace's reviews by Shoal's reviewer before `id` that returned
/// findings, oldest first: the history a new review receives.
pub fn earlier(
    db: &Connection,
    records: &dyn Records,
    workspace_id: &SpaceId,
    id: ReviewId,
) -> Result<Vec<Review>> {
    let ids: Vec<ReviewId> = db
        .prepare(
            "SELECT id FROM reviews WHERE workspace_id=?1 AND id<?2 AND state=?3
                AND opener='shoal' ORDER BY id",
        )?
        .query_map(params![workspace_id, id, ReviewState::Finished], |row| {
            row.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?;
    ids.into_iter()
        .filter_map(|id| load(db, records, id).transpose())
        .collect()
}

fn review(row: &Row) -> rusqlite::Result<Review> {
    let record = row.get::<_, Json<ReviewRecord>>("record")?.into_inner();
    Ok(Review {
        id: row.get("id")?,
        workspace_id: row.get("workspace_id")?,
        // Read from the spaces' records by [`named`].
        workspace: SpaceName::from(String::new()),
        target: target::read(row.get("target")?),
        author: author(row)?,
        reviewer: record.reviewer,
        state: row.get("state")?,
        failure: row.get("failure")?,
        head: record.head,
        base: record.base,
        created_at: record.created_at,
        started_at: record.started_at,
        ended_at: record.ended_at,
        summary: record.summary,
        verdict: row.get("verdict")?,
        threads: Vec::new(),
        reopened: Vec::new(),
        posted: row.get::<_, Option<_>>("posted")?.map(records::read_posted),
        outdated: None,
    })
}

/// Who wrote the review in `row`: Shoal, with the agent and model its
/// reviewer runs, the user, or a space, which [`named`] names.
fn author(row: &Row) -> rusqlite::Result<Author> {
    Ok(match row.get("opener")? {
        Sender::Shoal => Author::Shoal {
            agent: row.get("agent")?,
            model: (row.get::<_, Option<_>>("model")?)
                .map(records::read_model)
                .unwrap_or_default(),
        },
        Sender::User => Author::User,
        Sender::Space => Author::Space {
            space: ThreadSpace::here(row.get("opener_id")?),
        },
    })
}

/// `review` with the threads it opened and those it reopened.
fn with_threads(db: &Connection, records: &dyn Records, mut review: Review) -> Result<Review> {
    review.threads = records.threads().review_threads(db, review.id)?;
    let reopened = reopens::threads(db, review.id)?;
    review.reopened = records.threads().threads(db, &reopened)?;
    Ok(review)
}

/// The JSON in column `index`, refusing what does not parse.
#[cfg(test)]
mod tests;
