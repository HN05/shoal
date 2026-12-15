//! Reviews the user or a space writes.
use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{alerts::AlertKind, space_names::SpaceSelector, time::UnixTime};
use shoal_store::Write;

use crate::{
    Reviews,
    daemon::{Daemon, Records},
    log,
    reviews::{Review, ReviewId},
    validate,
};

mod pending;
pub mod store;

pub use pending::Pending;

/// Longest summary of a review its writer submits, in bytes: half of the
/// message that delivers it, so its comments and how to answer them fit.
pub const MAX_SUMMARY_LEN: usize = validate::MAX_AGENT_MESSAGE_LEN / 2;

/// Who writes a review: the user, or a space's agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Writer {
    User,
    Space(SpaceId),
}

impl Writer {
    /// The writer a request of the space `space` speaks for, the user
    /// without one.
    pub fn of(space: Option<&SpaceId>) -> Self {
        match space {
            Some(space) => Self::Space(space.clone()),
            None => Self::User,
        }
    }

    /// The writer the party `party` speaks for: the root's, at space 0, is
    /// the user.
    pub fn of_party(party: &SpaceId) -> Self {
        Self::of(party.clone().unless_root().as_ref())
    }
}

impl Reviews {
    /// `writer`'s pending reviews, oldest first.
    pub async fn pending_reviews(
        &self,
        daemon: &dyn Daemon,
        writer: Writer,
    ) -> Result<Vec<Review>> {
        let records = self.records.clone();
        let reviews = self
            .store
            .read(move |tx| {
                let ids = store::pending_by(tx.state(), &writer);
                (ids.into_iter())
                    .filter_map(|id| crate::store::load(tx, &*records, id).transpose())
                    .collect::<Result<Vec<_>>>()
            })
            .await?;
        let mut reviews = reviews;
        crate::view::annotate(daemon, &mut reviews).await;
        Ok(reviews)
    }

    /// Submit `writer`'s pending review of the workspace `selector` names
    /// at the workspace's HEAD with `summary`, approving its work when
    /// `approve`, and deliver its comments together.
    pub async fn submit(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        writer: Writer,
        approve: bool,
        summary: Option<String>,
    ) -> Result<Review> {
        if let Some(summary) = &summary {
            validate_summary(summary)?;
        }
        let id = match self.pending_of(daemon, selector, &writer).await? {
            Some(id) => id,
            // An approval needs no comment to start the review it submits.
            None if approve => self.start_approval(daemon, selector, &writer).await?,
            None => bail!(
                "no pending review of {selector} is yours; open its first comment with shoal \
                 thread open --space <space> --severity, or approve it with --approve"
            ),
        };
        let review = self.stored(id).await?;
        let workspace = daemon
            .spaces()
            .workspace_by_id(&review.workspace_id)
            .await?;
        let head = daemon.worktrees().head(&workspace).await?;
        let base = daemon.worktrees().diff_base(&workspace.id).await?;
        let (records, now) = (self.records.clone(), UnixTime::now());
        let workspace_id = workspace.id.clone();
        (self.store)
            .write(move |tx| {
                let submitted = crate::store::Submitted {
                    commits: Some(crate::store::Commits {
                        head: &head,
                        base: &base,
                    }),
                    summary: summary.as_deref(),
                    approve,
                };
                let moved =
                    crate::store::submit(tx, &*records, id, &workspace_id, &submitted, now)?;
                crate::store::ensure_moved(moved)
            })
            .await?;
        daemon.threads().review_threads_changed(&workspace).await;
        self.deliver(daemon, id).await;
        self.review(daemon, id).await
    }

    /// Start `writer`'s review of the workspace `selector` names, which an
    /// approval submits without comments; a space never reviews its own.
    async fn start_approval(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        writer: &Writer,
    ) -> Result<ReviewId> {
        let workspace = daemon.spaces().workspace(selector).await?;
        ensure!(
            *writer != Writer::Space(workspace.id.clone()),
            "a space does not review its own work; ask its coordinator, or shoal review request"
        );
        let (id, writer) = (workspace.id.clone(), writer.clone());
        let started = (self.store)
            .write(move |tx| store::joined(tx, &id, &writer, true))
            .await?;
        started.with_context(|| format!("{selector} is no workspace to review"))
    }

    /// Cancel review `id`, else `writer`'s pending review of the workspace
    /// `selector` names, with its threads; `by` is the space that asks,
    /// none for the user.
    pub async fn cancel(
        &self,
        daemon: &dyn Daemon,
        selector: Option<&SpaceSelector>,
        id: Option<ReviewId>,
        by: Option<SpaceId>,
    ) -> Result<Review> {
        let writer = Writer::of(by.as_ref());
        let id = match (id, selector) {
            (Some(id), _) => id,
            (None, Some(selector)) => match self.pending_of(daemon, selector, &writer).await? {
                Some(id) => id,
                None => (self.pending_of_reviewers(daemon, selector).await?)
                    .with_context(|| format!("no review of {selector} is yours to cancel"))?,
            },
            (None, None) => bail!("name a review or a workspace"),
        };
        self.cancel_written(daemon, id, &writer).await
    }

    /// `writer`'s pending review of the workspace `selector` names.
    pub(crate) async fn pending_of(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        writer: &Writer,
    ) -> Result<Option<ReviewId>> {
        let workspace = daemon.spaces().workspace(selector).await?;
        Ok(store::pending_of(
            &self.store.state(),
            &workspace.id,
            writer,
        ))
    }

    /// The pending review a reviewer writes of the workspace `selector`
    /// names, refused when several do.
    pub(crate) async fn pending_of_reviewers(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Option<ReviewId>> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let rows = crate::store::by_reviewers(&self.store.state(), &workspace.id);
        crate::store::select::pending(&rows)
    }

    /// Cancel the pending review `id` that `writer` wrote, or any for the
    /// user, or one a reviewer writes, with its threads.
    pub(crate) async fn cancel_written(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        writer: &Writer,
    ) -> Result<Review> {
        let review = self.stored(id).await?;
        ensure_writes(&review, writer)?;
        let by = match writer {
            Writer::Space(space) => Some(space.clone()),
            Writer::User => None,
        };
        let (records, now) = (self.records.clone(), UnixTime::now());
        let ends_request = self
            .store
            .write(move |tx| {
                let cancelled = crate::store::cancel(tx, &*records, id, by.as_ref(), now)?;
                crate::store::ensure_moved(cancelled)?;
                Ok(crate::store::ends_request(&tx.state(), id))
            })
            .await?;
        let workspace = daemon
            .spaces()
            .workspace_by_id(&review.workspace_id)
            .await?;
        daemon.threads().review_threads_changed(&workspace).await;
        if let Some(reviewer) = review.reviewer() {
            // Those waiting on a reviewer's review hear it ended, as of a
            // submit, and the reviewer stops writing it.
            if ends_request {
                self.deliver(daemon, id).await;
            }
            tell_reviewer_cancelled(daemon, &review, &reviewer.id).await;
        }
        self.review(daemon, id).await
    }
}

/// Tell the reviewer in `reviewer` that `review`, which it writes, was
/// cancelled.
async fn tell_reviewer_cancelled(daemon: &dyn Daemon, review: &Review, reviewer: &SpaceId) {
    let stop = format!(
        "{} was cancelled; stop writing it and run shoal sleep.",
        review.selector()
    );
    let id = review.id;
    let told = daemon
        .messages()
        .message(reviewer, AlertKind::Message, stop);
    if let Err(error) = told.await {
        log!("telling the reviewer of review {id}: {error:#}");
    }
}

/// Refuse a summary that is empty, holds control characters other than
/// newlines and tabs, or leaves the message that delivers it no room for
/// its comments.
pub(crate) fn validate_summary(summary: &str) -> Result<()> {
    validate::agent_message(summary).context("invalid summary")?;
    ensure!(
        summary.len() <= MAX_SUMMARY_LEN,
        "a review's summary is at most {MAX_SUMMARY_LEN} bytes"
    );
    Ok(())
}

/// Cancel the pending reviews the space `space` writes, as a reviewer or
/// otherwise, and those of it, with their threads, as its removal does in
/// its transaction: their comments reached nobody, and a restore could
/// never submit them.
pub fn drop_pending_of_removed(
    tx: &Write<'_>,
    records: &dyn Records,
    space: &SpaceId,
) -> Result<()> {
    let state = tx.state();
    let mut pending = store::pending_by(&state, &Writer::Space(space.clone()));
    pending.extend(crate::store::reviewing(&state, space));
    pending.extend(store::pending_of_workspace(&state, space));
    let now = UnixTime::now();
    for id in pending {
        // One that ended keeps what its end left of its threads.
        let _ended = crate::store::cancel(tx, records, id, None, now)?;
    }
    Ok(())
}

/// Cancel the pending reviews of the workspace `space`, whose worktree goes
/// while the space stays, as a conversion into a chat leaves it: none could
/// be submitted without it. Finished reviews and those the space writes
/// stay.
pub fn cancel_pending_of_target(
    tx: &Write<'_>,
    records: &dyn Records,
    space: &SpaceId,
) -> Result<()> {
    let pending = store::pending_of_workspace(&tx.state(), space);
    let now = UnixTime::now();
    for id in pending {
        let _ended = crate::store::cancel(tx, records, id, None, now)?;
    }
    Ok(())
}

/// Whether `writer` wrote `review`, or is the user, who acts on any.
fn writes(review: &Review, writer: &Writer) -> bool {
    match (&review.author, writer) {
        (_, Writer::User) => true,
        (crate::reviews::Author::Space { space }, Writer::Space(id)) => space.id == *id,
        // The request's scope reached the reviewed workspace, whose
        // reviewer's review is the workspace's to cancel.
        (crate::reviews::Author::Reviewer { .. }, Writer::Space(_)) => true,
        (crate::reviews::Author::User, Writer::Space(_)) => false,
    }
}

/// Refuse `writer` acting on `review` unless it wrote it or a reviewer
/// writes it; the user acts on any.
fn ensure_writes(review: &Review, writer: &Writer) -> Result<()> {
    ensure!(
        writes(review, writer),
        "{} is {}'s, who submits or cancels it",
        review.selector(),
        review.author.label()
    );
    Ok(())
}

#[cfg(test)]
mod tests;
