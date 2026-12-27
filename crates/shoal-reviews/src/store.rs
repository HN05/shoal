use anyhow::{Context as _, Result, anyhow};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;
use shoal_store::transitions::Transition;
use shoal_store::{Key, Read, State, Write};

use records::{BY_OPENER, BY_WORKSPACE, ReviewKind, ReviewWriter, StoredPart, StoredReview};

use crate::{
    agent::Agent,
    daemon::Records,
    git::series::SeriesCommit,
    influences,
    reviews::{
        self, Author, CommitPart, Influence, Publication, Review, ReviewId, ReviewState,
        ReviewStatus, ReviewTarget, Verdict,
    },
};
use shoal_protocol::threads::ThreadSpace;
use shoal_protocol::{space_names::SpaceName, time::UnixTime};
use shoal_selectors::Selector;

pub(crate) mod completion;
mod opener;
pub(crate) mod records;
pub(crate) mod reopens;
pub(crate) mod select;
pub(crate) mod target;

pub(crate) use opener::{Opener, OpenerKind, StoredForge};

pub(crate) fn ensure_moved(moved: Transition<ReviewState>) -> Result<()> {
    match moved {
        Transition::Moved => Ok(()),
        Transition::Stale(state) => Err(refusal(Some(state))),
        Transition::Gone => Err(refusal(None)),
    }
}

pub(crate) fn refusal(state: Option<ReviewState>) -> anyhow::Error {
    match state {
        Some(state) => anyhow!("the review is {state}"),
        None => anyhow!("the review is gone"),
    }
}

pub(crate) fn selector(state: &State, id: ReviewId) -> Option<Selector> {
    let review = stored(state, id)?;
    Some(stored_selector(state, review))
}

fn stored_selector(state: &State, review: &StoredReview) -> Selector {
    let workspace = shoal_store::spaces::named(state, &review.workspace_id);
    reviews::selector(workspace.and_then(|named| named.number), review.number)
}

pub struct Commits<'a> {
    pub head: &'a CommitId,
    pub base: &'a CommitId,
}

pub(crate) fn insert(
    tx: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    opener: &Opener<'_>,
    (commits, part): (Option<Commits<'_>>, Option<StoredPart>),
    now: UnixTime,
) -> Result<ReviewId> {
    let writer = ReviewWriter::new();
    let id = ReviewId(shoal_store::kind_ids::next(tx, &writer));
    let number = records::next_number(&tx.state(), workspace_id);
    let written_by = (opener.kind(), opener.space(), opener.agent().cloned());
    let review = StoredReview {
        head: commits.as_ref().map(|commits| commits.head.clone()),
        base: commits.as_ref().map(|commits| commits.base.clone()),
        part,
        forge: opener.forge(),
        ..StoredReview::new(
            (id, number),
            (workspace_id, target::stored(target)),
            written_by,
            now,
        )
    };
    tx.put(&writer, review);
    Ok(id)
}

pub fn request(
    tx: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    (reviewer, agent): (&SpaceId, &Agent),
    commits: Commits<'_>,
    now: UnixTime,
) -> Result<ReviewId> {
    ensure_free(&tx.state(), reviewer)?;
    let opener = Opener::Reviewer {
        space: reviewer,
        agent,
    };
    insert(
        tx,
        workspace_id,
        target,
        &opener,
        (Some(commits), None),
        now,
    )
}

pub fn request_series(
    tx: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    (reviewer, agent): (&SpaceId, &Agent),
    (series, commits): (Commits<'_>, &[SeriesCommit]),
    now: UnixTime,
) -> Result<ReviewId> {
    ensure_free(&tx.state(), reviewer)?;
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
            tx,
            workspace_id,
            target,
            &opener,
            (Some(reviewed), Some(part)),
            now,
        )?;
        if lead.is_none() {
            lead = Some(id);
            change_record(tx, id, |record| {
                if let Some(part) = &mut record.part {
                    part.lead = id;
                }
            });
        }
    }
    lead.context("a series to review has commits")
}

/// Checked in the write that records the request, so of two requests at
/// once the second is refused before its reviewer's checkout moves.
fn ensure_free(state: &State, reviewer: &SpaceId) -> Result<()> {
    if let Some(review) = reviewing(state, reviewer).and_then(|id| selector(state, id)) {
        anyhow::bail!(
            "its reviewer is still writing {review}; wait for it, or cancel it with shoal \
             review cancel {review}"
        );
    }
    Ok(())
}

fn stored(state: &State, id: ReviewId) -> Option<&StoredReview> {
    state.get::<ReviewKind>(&records::review_key(id))
}

fn of_workspace<'s>(
    state: &'s State,
    workspace: &SpaceId,
) -> impl Iterator<Item = &'s StoredReview> {
    state.find::<ReviewKind>(&BY_WORKSPACE, &Key::new(workspace.as_str()))
}

pub(crate) fn forge_keys(state: &State, workspace_id: &SpaceId) -> Vec<String> {
    (of_workspace(state, workspace_id))
        .filter_map(|review| review.forge.as_ref().map(|forge| forge.key.clone()))
        .collect()
}

fn written_by<'s>(
    state: &'s State,
    opener: OpenerKind,
    id: &SpaceId,
) -> impl Iterator<Item = &'s StoredReview> {
    state.find::<ReviewKind>(&BY_OPENER, &records::opener_key(opener, id))
}

fn oldest_first<'s>(reviews: impl Iterator<Item = &'s StoredReview>) -> Vec<ReviewId> {
    let mut ids: Vec<ReviewId> = reviews.map(|review| review.id).collect();
    ids.sort();
    ids
}

pub(crate) fn ask(
    tx: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    asked: (&SpaceId, &Agent),
    (commits, parts): (Commits<'_>, Option<&[SeriesCommit]>),
    now: UnixTime,
) -> Result<ReviewId> {
    match parts {
        None => request(tx, workspace_id, target, asked, commits, now),
        Some(parts) => request_series(tx, workspace_id, target, asked, (commits, parts), now),
    }
}

pub(crate) fn wake(
    tx: &Write<'_>,
    workspace_id: &SpaceId,
    target: &ReviewTarget,
    (reviewer, agent): (&SpaceId, &Agent),
    asked: (Commits<'_>, Option<&[SeriesCommit]>),
    now: UnixTime,
) -> Result<Option<ReviewId>> {
    if influences::influenced(&tx.state(), reviewer) {
        return Ok(None);
    }
    ask(tx, workspace_id, target, (reviewer, agent), asked, now).map(Some)
}

pub fn written_by_reviewers(state: &State, spaces: &[SpaceId]) -> Option<ReviewId> {
    let pending = |review: &&StoredReview| {
        review.opener == OpenerKind::Reviewer && review.state == ReviewState::Pending
    };
    spaces.iter().find_map(|space| {
        let of = of_workspace(state, space).filter(pending);
        let by = written_by(state, OpenerKind::Reviewer, space).filter(pending);
        oldest_first(of.chain(by)).into_iter().next()
    })
}

pub(crate) fn pending_written(
    state: &State,
    opener: OpenerKind,
    id: &SpaceId,
) -> Vec<(SpaceId, ReviewId)> {
    let pending =
        written_by(state, opener, id).filter(|review| review.state == ReviewState::Pending);
    let mut written: Vec<(SpaceId, ReviewId)> = pending
        .map(|review| (review.workspace_id.clone(), review.id))
        .collect();
    written.sort_by_key(|(_, id)| *id);
    written
}

pub(crate) fn pending_of_workspace(state: &State, workspace: &SpaceId) -> Vec<ReviewId> {
    let pending =
        of_workspace(state, workspace).filter(|review| review.state == ReviewState::Pending);
    oldest_first(pending)
}

pub(crate) fn opener(state: &State, id: ReviewId) -> Option<(OpenerKind, SpaceId)> {
    stored(state, id).map(|review| (review.opener, review.opener_id.clone()))
}

pub(crate) fn is_reviewer(state: &State, id: &SpaceId) -> bool {
    written_by(state, OpenerKind::Reviewer, id).next().is_some()
}

pub(crate) fn finished_by(
    db: &Read<'_>,
    records: &dyn Records,
    reviewer: &SpaceId,
) -> Result<Vec<Review>> {
    let finished = written_by(db.state(), OpenerKind::Reviewer, reviewer)
        .filter(|review| review.state == ReviewState::Finished);
    (oldest_first(finished).into_iter())
        .filter_map(|id| load(db, records, id).transpose())
        .collect()
}

pub fn reviewing(state: &State, reviewer: &SpaceId) -> Option<ReviewId> {
    all_reviewing(state, reviewer).into_iter().next()
}

/// None for a review whose request has yet to reach the reviewer, since its
/// checkout may not have moved to the reviewed commit.
pub fn continue_message(state: &State, reviewer: &SpaceId) -> Option<String> {
    let id = reviewing(state, reviewer).filter(|id| !untold(state, *id))?;
    let review = selector(state, id)?;
    Some(format!(
        "You stopped before you submitted {review}. Continue it: shoal view {review} shows the \
         findings you opened, and shoal review submit finishes it."
    ))
}

/// The review each reviewer writes now, where it was requested at `before`
/// or earlier.
pub(crate) fn reviewing_since(state: &State, before: UnixTime) -> Vec<(ReviewId, SpaceId)> {
    let pending = (state.all::<ReviewKind>()).filter(|review| {
        review.opener == OpenerKind::Reviewer && review.state == ReviewState::Pending
    });
    let old = pending.filter(|review| review.created_at <= before);
    old.filter(|review| reviewing(state, &review.opener_id) == Some(review.id))
        .map(|review| (review.id, review.opener_id.clone()))
        .collect()
}

pub(crate) fn stalled_turn(state: &State, id: ReviewId) -> Option<i64> {
    stored(state, id).and_then(|review| review.stalled_turn)
}

pub(crate) fn set_stalled_turn(tx: &Write<'_>, id: ReviewId, turn: i64) {
    change_record(tx, id, |review| review.stalled_turn = Some(turn));
}

pub(crate) fn all_reviewing(state: &State, reviewer: &SpaceId) -> Vec<ReviewId> {
    let pending = written_by(state, OpenerKind::Reviewer, reviewer)
        .filter(|review| review.state == ReviewState::Pending);
    oldest_first(pending)
}

/// Exactly one transaction sees the series' last pending review end, so a
/// submit and a cancel that cross deliver the series once.
pub(crate) fn ends_request(state: &State, id: ReviewId) -> bool {
    let in_series = stored(state, id).is_some_and(|review| review.part.is_some());
    match (in_series, reviewer(state, id)) {
        (true, Some(reviewer)) => all_reviewing(state, &reviewer).is_empty(),
        _ => true,
    }
}

pub(crate) fn series_of(db: &Read<'_>, records: &dyn Records, id: ReviewId) -> Result<Vec<Review>> {
    let state = db.state();
    let Some(workspace) = stored(state, id).map(|review| review.workspace_id.clone()) else {
        return Ok(Vec::new());
    };
    let mut rows: Vec<(ReviewId, StoredReview)> = of_workspace(state, &workspace)
        .filter(|review| review.id >= id)
        .map(|review| (review.id, review.clone()))
        .collect();
    rows.sort_by_key(|(id, _)| *id);
    (select::in_series(rows, id).into_iter())
        .filter_map(|id| load(db, records, id).transpose())
        .collect()
}

pub(crate) fn by_reviewers(
    state: &State,
    records: &dyn Records,
    workspace_id: &SpaceId,
) -> Vec<select::ReviewerRow> {
    let reviews =
        of_workspace(state, workspace_id).filter(|review| review.opener == OpenerKind::Reviewer);
    reviewer_rows(state, records, reviews)
}

pub(crate) fn by_top_level_reviewers(
    state: &State,
    records: &dyn Records,
) -> Vec<select::ReviewerRow> {
    let reviews = (state.all::<ReviewKind>()).filter(|review| {
        review.opener == OpenerKind::Reviewer && review.opener_id == review.workspace_id
    });
    reviewer_rows(state, records, reviews)
}

/// The agent that writes or wrote `review` as its reviewer. A pending
/// review's is the one its reviewer runs now, which the queue may choose
/// after the request, and a switch may change.
fn reviewer_agent(state: &State, records: &dyn Records, review: &StoredReview) -> Option<Agent> {
    let expected = review.agent.clone()?;
    let current = (review.state == ReviewState::Pending)
        .then(|| records.spaces().agent(state, &review.opener_id))
        .flatten();
    Some(current.unwrap_or(expected))
}

fn reviewer_rows<'s>(
    state: &State,
    records: &dyn Records,
    reviews: impl Iterator<Item = &'s StoredReview>,
) -> Vec<select::ReviewerRow> {
    let mut rows: Vec<select::ReviewerRow> = reviews
        .filter_map(|review| {
            let lead = review.part.as_ref().map_or(review.id, |part| part.lead);
            let head = (review.part.as_ref())
                .map_or(review.head.clone(), |part| Some(part.series.clone()));
            Some(select::ReviewerRow {
                id: review.id,
                selector: stored_selector(state, review),
                lead,
                influenced: influences::influenced(state, &review.opener_id),
                reviewer: review.opener_id.clone(),
                agent: reviewer_agent(state, records, review)?,
                target: target::read(&review.target),
                state: review.state,
                head,
            })
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.id));
    rows
}

pub fn reviewer(state: &State, id: ReviewId) -> Option<SpaceId> {
    stored(state, id)
        .filter(|review| review.opener == OpenerKind::Reviewer)
        .map(|review| review.opener_id.clone())
}

pub(crate) fn change_record(tx: &Write<'_>, id: ReviewId, change: impl FnOnce(&mut StoredReview)) {
    let Some(mut review) = stored(&tx.state(), id).cloned() else {
        return;
    };
    change(&mut review);
    tx.put(&ReviewWriter::new(), review);
}

/// Ending a review records the agent that wrote it.
fn transition(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    from: &[ReviewState],
    to: ReviewState,
) -> Transition<ReviewState> {
    let state = tx.state();
    let Some(review) = stored(&state, id) else {
        return Transition::Gone;
    };
    let current = review.state;
    if !from.contains(&current) {
        return Transition::Stale(current);
    }
    let agent = reviewer_agent(&state, records, review);
    change_record(tx, id, |review| {
        review.state = to;
        review.agent = agent;
    });
    Transition::Moved
}

pub(crate) fn untold(state: &State, id: ReviewId) -> bool {
    stored(state, id).is_some_and(|review| review.untold)
}

pub(crate) fn set_untold(tx: &Write<'_>, id: ReviewId, untold: bool) {
    change_record(tx, id, |review| review.untold = untold);
}

pub fn state(state: &State, id: ReviewId) -> Option<ReviewState> {
    stored(state, id).map(|review| review.state)
}

pub(crate) fn verdict(approve: bool, comments: usize) -> Verdict {
    match (approve, comments) {
        (true, _) => Verdict::Approve,
        (false, 0) => Verdict::Comment,
        (false, _) => Verdict::RequestChanges,
    }
}

pub struct Submitted<'a> {
    pub commits: Option<Commits<'a>>,
    pub summary: Option<&'a str>,
    pub approve: bool,
}

pub fn submit(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    workspace: &SpaceId,
    submitted: &Submitted<'_>,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved = transition(
        tx,
        records,
        id,
        &[ReviewState::Pending],
        ReviewState::Finished,
    );
    if moved != Transition::Moved {
        return Ok(moved);
    }
    let comments = records.threads().review_threads(&tx.read(), id)?.len();
    change_record(tx, id, |review| {
        review.verdict = Some(verdict(submitted.approve, comments));
        if let Some(commits) = &submitted.commits {
            review.head = Some(commits.head.clone());
            review.base = Some(commits.base.clone());
        }
        review.summary = submitted.summary.map(str::to_owned);
        review.ended_at = Some(now);
    });
    if let Some(reviewer) = reviewer(&tx.state(), id) {
        reopens::post_held(tx, records, id, (workspace, &reviewer))?;
    }
    records.threads().release_review_threads(tx, id)?;
    Ok(moved)
}

/// A review of one commit of a series is cancelled with the series' other
/// pending reviews, since its reviewer writes them as one request.
pub fn cancel(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    by: Option<&SpaceId>,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved = cancel_one(tx, records, id, by, now)?;
    let state = tx.state();
    let in_series = stored(&state, id).is_some_and(|review| review.part.is_some());
    if moved == Transition::Moved
        && in_series
        && let Some(reviewer) = reviewer(&state, id)
    {
        for rest in all_reviewing(&tx.state(), &reviewer) {
            let _moved = cancel_one(tx, records, rest, by, now)?;
        }
    }
    Ok(moved)
}

fn cancel_one(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    by: Option<&SpaceId>,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved = transition(
        tx,
        records,
        id,
        &[ReviewState::Pending],
        ReviewState::Cancelled,
    );
    if moved == Transition::Moved {
        change_record(tx, id, |review| {
            review.cancelled_by = by.cloned();
            review.ended_at = Some(now);
        });
        records.threads().drop_review_threads(tx, id)?;
        reopens::drop_all(tx, id);
    }
    Ok(moved)
}

pub fn cancelled_by(state: &State, id: ReviewId) -> Option<SpaceId> {
    stored(state, id).and_then(|review| review.cancelled_by.clone())
}

pub fn set_published(tx: &Write<'_>, id: ReviewId, publication: &Publication) {
    change_record(tx, id, |review| {
        review.published = Some(records::stored_publication(publication));
    });
}

pub fn load(db: &Read<'_>, records: &dyn Records, id: ReviewId) -> Result<Option<Review>> {
    let state = db.state();
    let stored = stored(state, id).map(|stored| review(state, records, stored));
    let Some(review) = stored.transpose()? else {
        return Ok(None);
    };
    named(db, records, review)?
        .map(|review| with_details(db, records, review))
        .transpose()
}

fn named(db: &Read<'_>, records: &dyn Records, mut review: Review) -> Result<Option<Review>> {
    let workspace = records.spaces().thread_space(db, &review.workspace_id)?;
    let Some(name) = workspace.name else {
        return Ok(None);
    };
    review.workspace = name;
    review.workspace_number = workspace.number;
    if let Author::Space { space } | Author::Reviewer { space, .. } = &mut review.author {
        *space = records.spaces().thread_space(db, &space.id)?;
    }
    Ok(Some(review))
}

pub fn list(db: &Read<'_>, records: &dyn Records, ids: &[SpaceId]) -> Result<Vec<Review>> {
    let state = db.state();
    let mut reviews: Vec<&StoredReview> = (ids.iter())
        .flat_map(|id| of_workspace(state, id))
        .collect();
    reviews.sort_by_key(|review| std::cmp::Reverse(review.id));
    let mut listed = Vec::new();
    for review in reviews {
        if let Some(review) = named(db, records, self::review(state, records, review)?)? {
            listed.push(with_details(db, records, review)?);
        }
    }
    Ok(listed)
}

pub fn latest(
    db: &Read<'_>,
    records: &dyn Records,
    workspace_id: &SpaceId,
) -> Result<Option<Review>> {
    match latest_id(db.state(), workspace_id) {
        Some(id) => load(db, records, id),
        None => Ok(None),
    }
}

pub fn latest_status(
    db: &Read<'_>,
    records: &dyn Records,
    workspace_id: &SpaceId,
) -> Result<Option<ReviewStatus>> {
    let review = latest(db, records, workspace_id)?;
    Ok(review.as_ref().map(ReviewStatus::from))
}

pub fn reopened_threads(state: &State, id: ReviewId) -> Vec<i64> {
    reopens::threads(state, id)
}

pub fn numbered(state: &State, workspace_id: &SpaceId, number: u32) -> Option<ReviewId> {
    (of_workspace(state, workspace_id))
        .find(|review| review.number == number)
        .map(|review| review.id)
}

/// A pending review the user or a space writes is its writer's until
/// submitted.
fn latest_id(state: &State, workspace_id: &SpaceId) -> Option<ReviewId> {
    (of_workspace(state, workspace_id))
        .filter(|review| {
            review.state != ReviewState::Pending || review.opener == OpenerKind::Reviewer
        })
        .map(|review| review.id)
        .max()
}

fn review(state: &State, records: &dyn Records, stored: &StoredReview) -> Result<Review> {
    Ok(Review {
        id: stored.id,
        number: stored.number,
        workspace_id: stored.workspace_id.clone(),
        // Read from the spaces' records by [`named`].
        workspace: SpaceName::from(String::new()),
        workspace_number: None,
        target: target::read(&stored.target),
        author: author(state, records, stored)?,
        state: stored.state,
        head: stored.head.clone(),
        base: stored.base.clone(),
        created_at: stored.created_at,
        ended_at: stored.ended_at,
        summary: stored.summary.clone(),
        verdict: stored.verdict,
        threads: Vec::new(),
        reopened: Vec::new(),
        published: stored.published.as_ref().map(records::read_publication),
        // Read from the influences' records by [`with_details`].
        influences: Vec::new(),
        outdated: None,
        part: stored.part.clone().map(CommitPart::from),
    })
}

fn author(state: &State, records: &dyn Records, stored: &StoredReview) -> Result<Author> {
    let space = || ThreadSpace::here(stored.opener_id.clone());
    Ok(
        match (stored.opener, reviewer_agent(state, records, stored)) {
            (OpenerKind::Reviewer, Some(agent)) => Author::Reviewer {
                space: space(),
                agent,
            },
            (OpenerKind::User, _) => Author::User,
            (OpenerKind::Forge, _) => {
                let forge = (stored.forge.as_ref()).with_context(|| {
                    format!(
                        "review {} came from the forge but names no author there",
                        stored.id
                    )
                })?;
                Author::Forge {
                    login: forge.login.clone(),
                    user: forge.user,
                }
            }
            (OpenerKind::Space | OpenerKind::Reviewer, _) => Author::Space { space: space() },
        },
    )
}

fn with_details(db: &Read<'_>, records: &dyn Records, mut review: Review) -> Result<Review> {
    review.threads = records.threads().review_threads(db, review.id)?;
    let reopened = reopens::threads(db.state(), review.id);
    review.reopened = records.threads().threads(db, &reopened)?;
    review.influences = influences_of(db, records, &review)?;
    Ok(review)
}

fn influences_of(db: &Read<'_>, records: &dyn Records, review: &Review) -> Result<Vec<Influence>> {
    let Some(reviewer) = review.reviewer() else {
        return Ok(Vec::new());
    };
    let influences = influences::of_reviewer(db.state(), &reviewer.id);
    let vouched = stored(db.state(), review.id).map_or(0, |stored| stored.vouched);
    (influences::during(influences, review.id).enumerate())
        .map(|(at, influence)| influence_named(db, records, influence, at < vouched))
        .collect()
}

fn influence_named(
    db: &Read<'_>,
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

pub(crate) fn set_vouched(tx: &Write<'_>, id: ReviewId, count: usize) {
    change_record(tx, id, |review| review.vouched = count);
}

#[cfg(test)]
mod tests;
