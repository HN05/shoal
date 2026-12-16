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
        self, Author, CommitPart, Influence, Posted, Review, ReviewId, ReviewState, ReviewStatus,
        ReviewTarget, Verdict,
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

pub(crate) use opener::{Opener, OpenerKind};

/// Refuse the request whose move of the review found it `moved`
/// elsewhere, naming the state it holds.
pub(crate) fn ensure_moved(moved: Transition<ReviewState>) -> Result<()> {
    match moved {
        Transition::Moved => Ok(()),
        Transition::Stale(state) => Err(refusal(Some(state))),
        Transition::Gone => Err(refusal(None)),
    }
}

/// The refusal of a request that the review no longer takes, as it holds
/// `state`, or none once it is gone.
pub(crate) fn refusal(state: Option<ReviewState>) -> anyhow::Error {
    match state {
        Some(state) => anyhow!("the review is {state}"),
        None => anyhow!("the review is gone"),
    }
}

/// The selector of review `id`, such as `s3/review2`, while it exists.
pub(crate) fn selector(state: &State, id: ReviewId) -> Option<Selector> {
    let review = stored(state, id)?;
    Some(stored_selector(state, review))
}

fn stored_selector(state: &State, review: &StoredReview) -> Selector {
    let workspace = shoal_store::spaces::named(state, &review.workspace_id);
    reviews::selector(workspace.and_then(|named| named.number), review.number)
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

/// Record the review of `target` of the workspace `workspace_id` at
/// `commits` that a request asks of the reviewer in the space `reviewer`,
/// which runs `agent`, pending until the reviewer submits it.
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

/// Record the reviews of `target` of the workspace `workspace_id` that a
/// request asks of the reviewer in the space `reviewer`, which runs
/// `agent`: one of each of `commits`, on its own against its parent, of
/// the series `series` gives the head and base of, each pending until the
/// reviewer submits it. The first names the series, and is returned.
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

/// Refuse a request of the reviewer in the space `reviewer` while it
/// writes another review. Checked in the write that records the request,
/// so of two requests at once the second is refused before its reviewer's
/// checkout moves.
fn ensure_free(state: &State, reviewer: &SpaceId) -> Result<()> {
    if let Some(review) = reviewing(state, reviewer).and_then(|id| selector(state, id)) {
        anyhow::bail!(
            "its reviewer is still writing {review}; wait for it, or cancel it with shoal \
             review cancel {review}"
        );
    }
    Ok(())
}

/// The review `id`, none once it is gone.
fn stored(state: &State, id: ReviewId) -> Option<&StoredReview> {
    state.get::<ReviewKind>(&records::review_key(id))
}

/// The reviews of the workspace `workspace`.
fn of_workspace<'s>(
    state: &'s State,
    workspace: &SpaceId,
) -> impl Iterator<Item = &'s StoredReview> {
    state.find::<ReviewKind>(&BY_WORKSPACE, &Key::new(workspace.as_str()))
}

/// The reviews `opener` in the space `id` writes.
fn written_by<'s>(
    state: &'s State,
    opener: OpenerKind,
    id: &SpaceId,
) -> impl Iterator<Item = &'s StoredReview> {
    state.find::<ReviewKind>(&BY_OPENER, &records::opener_key(opener, id))
}

/// The IDs of `reviews`, oldest first.
fn oldest_first<'s>(reviews: impl Iterator<Item = &'s StoredReview>) -> Vec<ReviewId> {
    let mut ids: Vec<ReviewId> = reviews.map(|review| review.id).collect();
    ids.sort();
    ids
}

/// Record the reviews a request asks of the reviewer in the space
/// `reviewer`, which runs `agent`: one of the whole change `commits`, as
/// [`request`] does, or one of each commit of `parts`, as
/// [`request_series`] does, whose first it returns.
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

/// Record the reviews the reviewer in the space `reviewer` is woken for, as
/// [`ask`] does, unless anyone but the user influenced it since the request
/// found it: none then, since a request never wakes an influenced reviewer.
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

/// A pending review that a reviewer writes of one of `spaces`, or that one
/// of them writes as a reviewer.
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

/// The pending reviews `opener` in the space `id` writes, oldest first,
/// each with the workspace it is of.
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

/// The pending reviews of the workspace `workspace`, whoever writes them,
/// oldest first.
pub(crate) fn pending_of_workspace(state: &State, workspace: &SpaceId) -> Vec<ReviewId> {
    let pending =
        of_workspace(state, workspace).filter(|review| review.state == ReviewState::Pending);
    oldest_first(pending)
}

/// Who writes review `id`, and the space that does.
pub(crate) fn opener(state: &State, id: ReviewId) -> Option<(OpenerKind, SpaceId)> {
    stored(state, id).map(|review| (review.opener, review.opener_id.clone()))
}

/// Whether the space `id` is a reviewer's: one that a review names as its
/// reviewer.
pub(crate) fn is_reviewer(state: &State, id: &SpaceId) -> bool {
    written_by(state, OpenerKind::Reviewer, id).next().is_some()
}

/// The spaces of every reviewer, each once.
pub(crate) fn reviewer_spaces(state: &State) -> Vec<SpaceId> {
    let reviewers = (state.all::<ReviewKind>())
        .filter(|review| review.opener == OpenerKind::Reviewer)
        .map(|review| review.opener_id.clone());
    let mut spaces: Vec<SpaceId> = reviewers.collect();
    spaces.sort();
    spaces.dedup();
    spaces
}

/// The finished reviews the reviewer in the space `reviewer` wrote, with
/// their threads.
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

/// The pending review the reviewer in the space `reviewer` writes: of a
/// series it reviews commit by commit, the first it has yet to submit.
pub fn reviewing(state: &State, reviewer: &SpaceId) -> Option<ReviewId> {
    all_reviewing(state, reviewer).into_iter().next()
}

/// Every pending review the reviewer in the space `reviewer` writes,
/// oldest first: one, or the reviews of a series' commits it has yet to
/// submit.
pub(crate) fn all_reviewing(state: &State, reviewer: &SpaceId) -> Vec<ReviewId> {
    let pending = written_by(state, OpenerKind::Reviewer, reviewer)
        .filter(|review| review.state == ReviewState::Pending);
    oldest_first(pending)
}

/// Whether review `id`, which the caller's transaction just ended, ends
/// its request: a review of a whole change does, and of a series' reviews
/// the one that leaves none of them pending. Exactly one transaction sees
/// that, so a submit and a cancel that cross deliver the series once.
pub(crate) fn ends_request(state: &State, id: ReviewId) -> bool {
    let in_series = stored(state, id).is_some_and(|review| review.part.is_some());
    match (in_series, reviewer(state, id)) {
        (true, Some(reviewer)) => all_reviewing(state, &reviewer).is_empty(),
        _ => true,
    }
}

/// The reviews of the series review `id` is the first of, in its order,
/// with their threads; none for a review of a whole change.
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

/// The reviews reviewers wrote of the workspace `workspace_id`, newest
/// first, as the choice of a reviewer to wake reads them.
pub(crate) fn by_reviewers(state: &State, workspace_id: &SpaceId) -> Vec<select::ReviewerRow> {
    let reviews =
        of_workspace(state, workspace_id).filter(|review| review.opener == OpenerKind::Reviewer);
    reviewer_rows(state, reviews)
}

/// The reviews top-level reviewers wrote, each of a PR in the reviewer's
/// own workspace, newest first.
pub(crate) fn by_top_level_reviewers(state: &State) -> Vec<select::ReviewerRow> {
    let reviews = (state.all::<ReviewKind>()).filter(|review| {
        review.opener == OpenerKind::Reviewer && review.opener_id == review.workspace_id
    });
    reviewer_rows(state, reviews)
}

/// `reviews`, which reviewers wrote, newest first, as the choice of a
/// reviewer to wake reads them.
fn reviewer_rows<'s>(
    state: &State,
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
                agent: review.agent.clone()?,
                target: target::read(&review.target),
                state: review.state,
                head,
            })
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.id));
    rows
}

/// The space of the reviewer that writes review `id`, none for a review the
/// user or a space writes.
pub fn reviewer(state: &State, id: ReviewId) -> Option<SpaceId> {
    stored(state, id)
        .filter(|review| review.opener == OpenerKind::Reviewer)
        .map(|review| review.opener_id.clone())
}

/// Make `change` to review `id`, while it exists.
pub(crate) fn change_record(tx: &Write<'_>, id: ReviewId, change: impl FnOnce(&mut StoredReview)) {
    let Some(mut review) = stored(&tx.state(), id).cloned() else {
        return;
    };
    change(&mut review);
    tx.put(&ReviewWriter::new(), review);
}

/// Move review `id` to `to` from one of `from`: moved when it holds one,
/// stale in another state, gone when there is none.
fn transition(
    tx: &Write<'_>,
    id: ReviewId,
    from: &[ReviewState],
    to: ReviewState,
) -> Transition<ReviewState> {
    let Some(current) = stored(&tx.state(), id).map(|review| review.state) else {
        return Transition::Gone;
    };
    if !from.contains(&current) {
        return Transition::Stale(current);
    }
    change_record(tx, id, |review| review.state = to);
    Transition::Moved
}

/// Whether the reviewer review `id` was asked of has yet to be told.
pub(crate) fn untold(state: &State, id: ReviewId) -> bool {
    stored(state, id).is_some_and(|review| review.untold)
}

/// Record whether the reviewer review `id` was asked of has yet to be told.
pub(crate) fn set_untold(tx: &Write<'_>, id: ReviewId, untold: bool) {
    change_record(tx, id, |review| review.untold = untold);
}

/// The state of review `id`, none once it is gone.
pub fn state(state: &State, id: ReviewId) -> Option<ReviewState> {
    stored(state, id).map(|review| review.state)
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
    let moved = transition(tx, id, &[ReviewState::Pending], ReviewState::Finished);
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

/// End pending review `id` alone as cancelled, as [`cancel`] does.
fn cancel_one(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    by: Option<&SpaceId>,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved = transition(tx, id, &[ReviewState::Pending], ReviewState::Cancelled);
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

/// The space whose process cancelled the review.
pub fn cancelled_by(state: &State, id: ReviewId) -> Option<SpaceId> {
    stored(state, id).and_then(|review| review.cancelled_by.clone())
}

pub fn set_posted(tx: &Write<'_>, id: ReviewId, posted: &Posted) {
    change_record(tx, id, |review| {
        review.posted = Some(records::stored_posted(posted));
    });
}

/// Review `id` with its threads.
pub fn load(db: &Read<'_>, records: &dyn Records, id: ReviewId) -> Result<Option<Review>> {
    let Some(review) = stored(db.state(), id).map(review) else {
        return Ok(None);
    };
    named(db, records, review)?
        .map(|review| with_details(db, records, review))
        .transpose()
}

/// `review` with its workspace's name and number, and the number and name
/// of the space that wrote it, or none once the workspace is gone.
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

/// The reviews of the workspaces `ids`, newest first.
pub fn list(db: &Read<'_>, records: &dyn Records, ids: &[SpaceId]) -> Result<Vec<Review>> {
    let state = db.state();
    let mut reviews: Vec<&StoredReview> = (ids.iter())
        .flat_map(|id| of_workspace(state, id))
        .collect();
    reviews.sort_by_key(|review| std::cmp::Reverse(review.id));
    let mut listed = Vec::new();
    for review in reviews {
        if let Some(review) = named(db, records, self::review(review))? {
            listed.push(with_details(db, records, review)?);
        }
    }
    Ok(listed)
}

/// The workspace's newest review but one its writer has yet to submit; a
/// reviewer's shows while it reviews.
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

/// The workspace's newest review as lists show it, as [`latest`] picks it.
pub fn latest_status(
    db: &Read<'_>,
    records: &dyn Records,
    workspace_id: &SpaceId,
) -> Result<Option<ReviewStatus>> {
    let review = latest(db, records, workspace_id)?;
    Ok(review.as_ref().map(ReviewStatus::from))
}

/// The threads review `id` reopened or holds reopens of, which it counts
/// as findings beside those it opened.
pub fn reopened_threads(state: &State, id: ReviewId) -> Vec<i64> {
    reopens::threads(state, id)
}

/// The workspace's newest review but a pending one the user or a space
/// writes, which is its writer's until submitted.
/// The review numbered `number` among the workspace `workspace_id`'s.
pub fn numbered(state: &State, workspace_id: &SpaceId, number: u32) -> Option<ReviewId> {
    (of_workspace(state, workspace_id))
        .find(|review| review.number == number)
        .map(|review| review.id)
}

fn latest_id(state: &State, workspace_id: &SpaceId) -> Option<ReviewId> {
    (of_workspace(state, workspace_id))
        .filter(|review| {
            review.state != ReviewState::Pending || review.opener == OpenerKind::Reviewer
        })
        .map(|review| review.id)
        .max()
}

/// The review `stored` keeps, without its threads, its workspace's name
/// or its writer's.
fn review(stored: &StoredReview) -> Review {
    Review {
        id: stored.id,
        number: stored.number,
        workspace_id: stored.workspace_id.clone(),
        // Read from the spaces' records by [`named`].
        workspace: SpaceName::from(String::new()),
        workspace_number: None,
        target: target::read(&stored.target),
        author: author(stored),
        state: stored.state,
        head: stored.head.clone(),
        base: stored.base.clone(),
        created_at: stored.created_at,
        ended_at: stored.ended_at,
        summary: stored.summary.clone(),
        verdict: stored.verdict,
        threads: Vec::new(),
        reopened: Vec::new(),
        posted: stored.posted.as_ref().map(records::read_posted),
        // Read from the influences' records by [`with_details`].
        influences: Vec::new(),
        outdated: None,
        part: stored.part.clone().map(CommitPart::from),
    }
}

/// Who wrote the review `stored`: a reviewer, with its agent, the user, or
/// a space, which [`named`] names.
fn author(stored: &StoredReview) -> Author {
    let space = || ThreadSpace::here(stored.opener_id.clone());
    match (stored.opener, &stored.agent) {
        (OpenerKind::Reviewer, Some(agent)) => Author::Reviewer {
            space: space(),
            agent: agent.clone(),
        },
        (OpenerKind::User, _) => Author::User,
        (OpenerKind::Space | OpenerKind::Reviewer, _) => Author::Space { space: space() },
    }
}

/// `review` with the threads it opened and those it reopened, and the
/// influences that touched it.
fn with_details(db: &Read<'_>, records: &dyn Records, mut review: Review) -> Result<Review> {
    review.threads = records.threads().review_threads(db, review.id)?;
    let reopened = reopens::threads(db.state(), review.id);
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
    let vouched = stored(db.state(), review.id).map_or(0, |stored| stored.vouched);
    (influences::during(influences, review.id).enumerate())
        .map(|(at, influence)| influence_named(db, records, influence, at < vouched))
        .collect()
}

/// `influence` with the space that made it, by its number and name, and
/// whether the user `vouched` for the review over it.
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

/// Record that the user vouched for review `id` over its first `count`
/// influences, none to withdraw a vouch.
pub(crate) fn set_vouched(tx: &Write<'_>, id: ReviewId, count: usize) {
    change_record(tx, id, |review| review.vouched = count);
}

#[cfg(test)]
mod tests;
