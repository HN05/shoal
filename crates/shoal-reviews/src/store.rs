//! Review rows, each operation in the caller's connection or transaction.
use anyhow::{Context as _, Result, anyhow};
use rusqlite::{Connection, OptionalExtension, Row, params};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;
use shoal_store::records::Json;
use shoal_store::transitions::Transition;
use shoal_store::{Read, Write};

use records::{ReviewRecord, StoredPart, StoredReview};

use crate::{
    agent::Agent,
    daemon::Records,
    git::series::SeriesCommit,
    influences,
    reviews::{
        Author, CommitPart, Influence, Posted, Review, ReviewId, ReviewState, ReviewStatus,
        ReviewTarget, Verdict,
    },
};
use shoal_protocol::threads::ThreadSpace;
use shoal_protocol::{space_names::SpaceName, time::UnixTime};

mod opener;
mod records;
pub(crate) mod reopens;
pub(crate) mod select;
mod target;

pub(crate) use opener::{Opener, OpenerKind};

shoal_store::lifecycle! {
    /// Where a review stands: pending while its reviewer or writer writes
    /// it, until it is submitted or cancelled.
    pub ReviewLifecycle(ReviewState) in reviews.state by id: ReviewId {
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

/// The commit a review covers and the one it is compared with.
pub struct Commits<'a> {
    pub head: &'a CommitId,
    pub base: &'a CommitId,
}

/// Record a new pending review of `target` of the workspace `workspace_id`,
/// which `opener` writes; a reviewer's records the `commits` it reviews,
/// and the `part` of a series they are.
pub(crate) fn insert(
    db: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    opener: &Opener<'_>,
    (commits, part): (Option<Commits<'_>>, Option<StoredPart>),
    now: UnixTime,
) -> Result<ReviewId> {
    let record = StoredReview {
        head: commits.as_ref().map(|commits| commits.head.clone()),
        base: commits.as_ref().map(|commits| commits.base.clone()),
        part,
        ..StoredReview::new(now)
    };
    db.execute(
        "INSERT INTO reviews(workspace_id,target,opener,opener_id,agent,state,record)
            VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            workspace_id,
            target::column(target),
            opener.kind(),
            opener.space(),
            opener.agent(),
            ReviewState::Pending,
            Json::<ReviewRecord>::new(record)
        ],
    )?;
    Ok(ReviewId(db.last_insert_rowid()))
}

/// Record the review of `target` of the workspace `workspace_id` at
/// `commits` that a request asks of the reviewer in the space `reviewer`,
/// which runs `agent`, pending until the reviewer submits it.
pub fn request(
    db: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    (reviewer, agent): (&SpaceId, &Agent),
    commits: Commits<'_>,
    now: UnixTime,
) -> Result<ReviewId> {
    ensure_free(db, reviewer)?;
    let opener = Opener::Reviewer {
        space: reviewer,
        agent,
    };
    insert(
        db,
        workspace_id,
        target,
        &opener,
        (Some(commits), None),
        now,
    )
}

/// Record the reviews of `target` of the workspace `workspace_id` that a
/// request asks of the reviewer in the space `reviewer`, which runs
/// `agent`: one of each of `commits`, on its own against its parent, of
/// the series `series` gives the head and base of, each pending until the
/// reviewer submits it. The first names the series, and is returned.
pub fn request_series(
    db: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    (reviewer, agent): (&SpaceId, &Agent),
    (series, commits): (Commits<'_>, &[SeriesCommit]),
    now: UnixTime,
) -> Result<ReviewId> {
    ensure_free(db, reviewer)?;
    let opener = Opener::Reviewer {
        space: reviewer,
        agent,
    };
    let count = u32::try_from(commits.len())?;
    let mut lead = None;
    for (position, commit) in (1..).zip(commits) {
        let part = StoredPart {
            series: series.head.clone(),
            base: series.base.clone(),
            lead: lead.unwrap_or(ReviewId(0)),
            position,
            count,
            subject: commit.subject.clone(),
            patch_id: commit.patch_id.clone(),
        };
        let reviewed = Commits {
            head: &commit.commit,
            base: &commit.parent,
        };
        let id = insert(
            db,
            workspace_id,
            target,
            &opener,
            (Some(reviewed), Some(part)),
            now,
        )?;
        if lead.is_none() {
            lead = Some(id);
            change_record(db, id, |record| {
                if let Some(part) = &mut record.part {
                    part.lead = id;
                }
            })?;
        }
    }
    lead.context("a series to review has commits")
}

/// Refuse a request of the reviewer in the space `reviewer` while it
/// writes another review. Checked in the write that records the request,
/// so of two requests at once the second is refused before its reviewer's
/// checkout moves.
fn ensure_free(db: &Connection, reviewer: &SpaceId) -> Result<()> {
    if let Some(review) = reviewing(db, reviewer)? {
        anyhow::bail!(
            "its reviewer is still writing review {review}; wait for it, or cancel it with \
             shoal review cancel {review}"
        );
    }
    Ok(())
}

/// A pending review that a reviewer writes of one of `spaces`, or that one
/// of them writes as a reviewer.
pub fn written_by_reviewers(db: &Connection, spaces: &[SpaceId]) -> Result<Option<ReviewId>> {
    let mut statement = db.prepare(
        "SELECT id FROM reviews WHERE opener=?1 AND state=?2 AND (workspace_id=?3 OR opener_id=?3)",
    )?;
    for space in spaces {
        let found = statement
            .query_row(
                params![OpenerKind::Reviewer, ReviewState::Pending, space],
                |row| row.get(0),
            )
            .optional()?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// Whether the space `id` is a reviewer's: one that a review names as its
/// reviewer.
pub(crate) fn is_reviewer(db: &Connection, id: &SpaceId) -> Result<bool> {
    Ok(db
        .query_row(
            "SELECT 1 FROM reviews WHERE opener=?1 AND opener_id=?2 LIMIT 1",
            params![OpenerKind::Reviewer, id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// The spaces of every reviewer, each once.
pub(crate) fn reviewer_spaces(db: &Connection) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare("SELECT DISTINCT opener_id FROM reviews WHERE opener=?1")?
        .query_map([OpenerKind::Reviewer], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The finished reviews the reviewer in the space `reviewer` wrote, with
/// their threads.
pub(crate) fn finished_by(
    db: &Read<'_>,
    records: &dyn Records,
    reviewer: &SpaceId,
) -> Result<Vec<Review>> {
    let ids: Vec<ReviewId> = db
        .prepare("SELECT id FROM reviews WHERE opener=?1 AND opener_id=?2 AND state=?3")?
        .query_map(
            params![OpenerKind::Reviewer, reviewer, ReviewState::Finished],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?;
    (ids.into_iter())
        .filter_map(|id| load(db, records, id).transpose())
        .collect()
}

/// The pending review the reviewer in the space `reviewer` writes: of a
/// series it reviews commit by commit, the first it has yet to submit.
pub fn reviewing(db: &Connection, reviewer: &SpaceId) -> Result<Option<ReviewId>> {
    Ok(all_reviewing(db, reviewer)?.into_iter().next())
}

/// Every pending review the reviewer in the space `reviewer` writes,
/// oldest first: one, or the reviews of a series' commits it has yet to
/// submit.
pub(crate) fn all_reviewing(db: &Connection, reviewer: &SpaceId) -> Result<Vec<ReviewId>> {
    Ok(db
        .prepare(
            "SELECT id FROM reviews WHERE opener=?1 AND opener_id=?2 AND state=?3 ORDER BY id",
        )?
        .query_map(
            params![OpenerKind::Reviewer, reviewer, ReviewState::Pending],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?)
}

/// Whether review `id`, which the caller's transaction just ended, ends
/// its request: a review of a whole change does, and of a series' reviews
/// the one that leaves none of them pending. Exactly one transaction sees
/// that, so a submit and a cancel that cross deliver the series once.
pub(crate) fn ends_request(db: &Connection, id: ReviewId) -> Result<bool> {
    let in_series = record(db, id)?.is_some_and(|record| record.part.is_some());
    match (in_series, reviewer(db, id)?) {
        (true, Some(reviewer)) => Ok(all_reviewing(db, &reviewer)?.is_empty()),
        _ => Ok(true),
    }
}

/// The reviews of the series review `id` is the first of, in its order,
/// with their threads; none for a review of a whole change.
pub(crate) fn series_of(db: &Read<'_>, records: &dyn Records, id: ReviewId) -> Result<Vec<Review>> {
    let Some(workspace) = workspace(db, id)? else {
        return Ok(Vec::new());
    };
    let rows = records_where(
        db,
        "workspace_id=?1 AND id>=?2 ORDER BY id",
        params![workspace, id],
    )?;
    (select::in_series(rows, id).into_iter())
        .filter_map(|id| load(db, records, id).transpose())
        .collect()
}

/// The workspace review `id` is of, none once it is gone.
fn workspace(db: &Connection, id: ReviewId) -> Result<Option<SpaceId>> {
    Ok(db
        .query_row(
            "SELECT workspace_id FROM reviews WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The reviews reviewers wrote of the workspace `workspace_id`, newest
/// first, as the choice of a reviewer to wake reads them.
pub(crate) fn by_reviewers(
    db: &Read<'_>,
    workspace_id: &SpaceId,
) -> Result<Vec<select::ReviewerRow>> {
    reviewer_rows(
        db,
        "workspace_id=?1 AND opener=?2",
        params![workspace_id, OpenerKind::Reviewer],
    )
}

/// The reviews top-level reviewers wrote, each of a PR in the reviewer's
/// own workspace, newest first.
pub(crate) fn by_top_level_reviewers(db: &Read<'_>) -> Result<Vec<select::ReviewerRow>> {
    reviewer_rows(
        db,
        "opener=?1 AND opener_id=workspace_id",
        params![OpenerKind::Reviewer],
    )
}

fn reviewer_rows(
    db: &Read<'_>,
    condition: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<select::ReviewerRow>> {
    Ok(db
        .prepare(&format!(
            "SELECT id,opener_id,agent,target,state,record FROM reviews WHERE {condition}
                ORDER BY id DESC"
        ))?
        .query_map(params, |row| {
            let reviewer: SpaceId = row.get(1)?;
            let id = row.get(0)?;
            let record = row.get::<_, Json<ReviewRecord>>(5)?.into_inner();
            let lead = record.part.as_ref().map_or(id, |part| part.lead);
            Ok(select::ReviewerRow {
                id,
                lead,
                influenced: influences::influenced(db.state(), &reviewer),
                reviewer,
                agent: row.get(2)?,
                target: target::read(row.get(3)?),
                state: row.get(4)?,
                head: record.part.map_or(record.head, |part| Some(part.series)),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The space of the reviewer that writes review `id`, none for a review the
/// user or a space writes.
pub fn reviewer(db: &Connection, id: ReviewId) -> Result<Option<SpaceId>> {
    Ok(db
        .query_row(
            "SELECT opener_id FROM reviews WHERE id=?1 AND opener=?2",
            params![id, OpenerKind::Reviewer],
            |row| row.get(0),
        )
        .optional()?)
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

/// Whether the reviewer review `id` was asked of has yet to be told.
pub(crate) fn untold(db: &Connection, id: ReviewId) -> Result<bool> {
    Ok(record(db, id)?.is_some_and(|record| record.untold))
}

/// Record whether the reviewer review `id` was asked of has yet to be told.
pub(crate) fn set_untold(db: &Write<'_>, id: ReviewId, untold: bool) -> Result<()> {
    change_record(db, id, |record| record.untold = untold)
}

/// The state of review `id`, none once it is gone.
pub fn state(db: &Connection, id: ReviewId) -> Result<Option<ReviewState>> {
    Ok(db
        .query_row("SELECT state FROM reviews WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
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

/// What submitting a review records: the commits a written review covers,
/// which a reviewer's recorded when it was requested, its summary and
/// whether it approves the work.
pub struct Submitted<'a> {
    pub commits: Option<Commits<'a>>,
    pub summary: Option<&'a str>,
    pub approve: bool,
}

/// Finish pending review `id` of the workspace `workspace` as `submitted`,
/// with the verdict its threads give: post the reopens it held and let its
/// threads post as any thread does.
pub fn submit(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    workspace: &SpaceId,
    submitted: &Submitted<'_>,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved =
        ReviewLifecycle::transition(tx, &id, &[ReviewState::Pending], ReviewState::Finished)?;
    if moved != Transition::Moved {
        return Ok(moved);
    }
    let comments = records.threads().review_threads(&tx.read(), id)?.len();
    tx.execute(
        "UPDATE reviews SET verdict=?2 WHERE id=?1",
        params![id, verdict(submitted.approve, comments)],
    )?;
    change_record(tx, id, |record| {
        if let Some(commits) = &submitted.commits {
            record.head = Some(commits.head.clone());
            record.base = Some(commits.base.clone());
        }
        record.summary = submitted.summary.map(str::to_owned);
        record.ended_at = Some(now);
    })?;
    if let Some(reviewer) = reviewer(tx, id)? {
        reopens::post_held(tx, records, id, (workspace, &reviewer))?;
    }
    records.threads().release_review_threads(tx, id)?;
    Ok(moved)
}

/// End pending review `id` as cancelled, for a process of the space `by`
/// when one asked, dropping its threads and the reopens it held; for a
/// review of one commit of a series, with the series' other pending
/// reviews, since its reviewer writes them as one request.
pub fn cancel(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    by: Option<&SpaceId>,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved = cancel_one(tx, records, id, by, now)?;
    let in_series = record(tx, id)?.is_some_and(|record| record.part.is_some());
    if moved == Transition::Moved
        && in_series
        && let Some(reviewer) = reviewer(tx, id)?
    {
        for rest in all_reviewing(tx, &reviewer)? {
            let _moved = cancel_one(tx, records, rest, by, now)?;
        }
    }
    Ok(moved)
}

/// End pending review `id` alone as cancelled, as [`cancel`] does.
fn cancel_one(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    by: Option<&SpaceId>,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved =
        ReviewLifecycle::transition(tx, &id, &[ReviewState::Pending], ReviewState::Cancelled)?;
    if moved == Transition::Moved {
        change_record(tx, id, |record| {
            record.cancelled_by = by.cloned();
            record.ended_at = Some(now);
        })?;
        records.threads().drop_review_threads(tx, id)?;
        reopens::drop_all(tx, id)?;
    }
    Ok(moved)
}

/// The space whose process cancelled the review.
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

const COLUMNS: &str = "id,workspace_id,target,agent,state,verdict,posted,opener,opener_id,record";

/// Review `id` with its threads.
pub fn load(db: &Read<'_>, records: &dyn Records, id: ReviewId) -> Result<Option<Review>> {
    load_record(db, records, id)?
        .map(|review| with_details(db, records, review))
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
    if let Author::Space { space } | Author::Reviewer { space, .. } = &mut review.author {
        *space = records.spaces().thread_space(db, &space.id)?;
    }
    Ok(Some(review))
}

/// The reviews of the workspaces `ids`, newest first.
pub fn list(db: &Read<'_>, records: &dyn Records, ids: &[SpaceId]) -> Result<Vec<Review>> {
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
            listed.push(with_details(db, records, review)?);
        }
    }
    Ok(listed)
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

/// The workspace's newest review but one its writer has yet to submit; a
/// reviewer's shows while it reviews.
pub fn latest(
    db: &Read<'_>,
    records: &dyn Records,
    workspace_id: &SpaceId,
) -> Result<Option<Review>> {
    match latest_id(db, workspace_id)? {
        Some(id) => load(db, records, id),
        None => Ok(None),
    }
}

/// The workspace's newest review as lists show it, as [`latest`] picks it.
pub fn latest_status(
    db: &Read<'_>,
    records: &dyn Records,
    workspace_id: &SpaceId,
) -> Result<Option<ReviewStatus>> {
    let review = latest(db, records, workspace_id)?;
    Ok(review.as_ref().map(ReviewStatus::from))
}

/// The workspace's newest review but a pending one the user or a space
/// writes, which is its writer's until submitted.
fn latest_id(db: &Connection, workspace_id: &SpaceId) -> Result<Option<ReviewId>> {
    Ok(db
        .prepare_cached(
            "SELECT MAX(id) FROM reviews WHERE workspace_id=?1 AND (state IS NOT ?2 OR opener=?3)",
        )?
        .query_row(
            params![workspace_id, ReviewState::Pending, OpenerKind::Reviewer],
            |row| row.get(0),
        )?)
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
        state: row.get("state")?,
        head: record.head,
        base: record.base,
        created_at: record.created_at,
        ended_at: record.ended_at,
        summary: record.summary,
        verdict: row.get("verdict")?,
        threads: Vec::new(),
        reopened: Vec::new(),
        posted: row.get::<_, Option<_>>("posted")?.map(records::read_posted),
        // Read from the influences' records by [`with_details`].
        influences: Vec::new(),
        outdated: None,
        part: record.part.map(CommitPart::from),
    })
}

/// Who wrote the review in `row`: a reviewer, with its agent, the user, or
/// a space, which [`named`] names.
fn author(row: &Row) -> rusqlite::Result<Author> {
    Ok(match row.get("opener")? {
        OpenerKind::Reviewer => Author::Reviewer {
            space: ThreadSpace::here(row.get("opener_id")?),
            agent: row.get::<_, Agent>("agent")?,
        },
        OpenerKind::User => Author::User,
        OpenerKind::Space => Author::Space {
            space: ThreadSpace::here(row.get("opener_id")?),
        },
    })
}

/// `review` with the threads it opened and those it reopened, and the
/// influences that touched it.
fn with_details(db: &Read<'_>, records: &dyn Records, mut review: Review) -> Result<Review> {
    review.threads = records.threads().review_threads(db, review.id)?;
    let reopened = reopens::threads(db, review.id)?;
    review.reopened = records.threads().threads(db, &reopened)?;
    review.influences = influences_of(db, records, &review)?;
    Ok(review)
}

/// The influences that touched `review`, each vouched for when it lies
/// within the user's vouch; none for a review the user or a space wrote.
fn influences_of(db: &Read<'_>, records: &dyn Records, review: &Review) -> Result<Vec<Influence>> {
    let Some(reviewer) = review.reviewer() else {
        return Ok(Vec::new());
    };
    let influences = influences::of_reviewer(db.state(), &reviewer.id);
    let vouched = record(db, review.id)?.map_or(0, |record| record.vouched);
    (influences::during(influences, review.id).enumerate())
        .map(|(at, influence)| influence_named(db, records, influence, at < vouched))
        .collect()
}

/// `influence` with the space that made it, by its number and name, and
/// whether the user `vouched` for the review over it.
fn influence_named(
    db: &Connection,
    records: &dyn Records,
    influence: influences::StoredInfluence,
    vouched: bool,
) -> Result<Influence> {
    Ok(Influence {
        kind: influence.kind,
        by: records.spaces().thread_space(db, &influence.by)?,
        at: influence.at,
        vouched,
    })
}

/// Record that the user vouched for review `id` over its first `count`
/// influences, none to withdraw a vouch.
pub(crate) fn set_vouched(db: &Write<'_>, id: ReviewId, count: usize) -> Result<()> {
    change_record(db, id, |record| record.vouched = count)
}

#[cfg(test)]
mod tests;
