//! Reviews the user or a space writes.
use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{space_names::SpaceSelector, time::UnixTime};
use shoal_store::Write;
use shoal_store::transitions::Transition;

use crate::{
    Reviews,
    daemon::{Daemon, Records},
    model::Workspace,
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
    /// Start `writer`'s pending review of the workspace `selector` names,
    /// or return the one it has.
    pub async fn start_written(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        writer: Writer,
    ) -> Result<Review> {
        let workspace = daemon.spaces().workspace(selector).await?;
        ensure_below(&workspace, &writer)?;
        let (id, now) = (workspace.id.clone(), UnixTime::now());
        let review = (self.store)
            .write(move |tx| store::start(tx, &id, &writer, now))
            .await?;
        self.review(daemon, review).await
    }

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
                let ids = store::pending_by(tx, &writer)?;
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
        let pending = self.pending_of(daemon, selector, &writer).await?;
        let id = pending.with_context(|| {
            format!("no pending review of {selector} is yours; start one with shoal review start")
        })?;
        let review = self.stored(id).await?;
        let workspace = daemon
            .spaces()
            .workspace_by_id(&review.workspace_id)
            .await?;
        let head = daemon.worktrees().head(&workspace).await?;
        let base = daemon.worktrees().diff_base(&workspace.id).await?;
        let (records, now) = (self.records.clone(), UnixTime::now());
        (self.store)
            .write(move |tx| {
                let comments = records.threads().review_threads(tx, id)?.len();
                let submitted = store::Submitted {
                    head: &head,
                    base: &base,
                    summary: summary.as_deref(),
                    verdict: crate::store::verdict(approve, comments),
                };
                let moved = store::submit(tx, id, &submitted, now)?;
                crate::store::ensure_moved(id, moved)?;
                records.threads().release_review_threads(tx, id)
            })
            .await?;
        daemon.threads().review_threads_changed(&workspace).await;
        self.deliver(daemon, id).await;
        self.review(daemon, id).await
    }

    /// `writer`'s pending review of the workspace `selector` names.
    pub(crate) async fn pending_of(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        writer: &Writer,
    ) -> Result<Option<ReviewId>> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let writer = writer.clone();
        (self.store)
            .read(move |db| store::pending_of(db, &workspace.id, &writer))
            .await
    }

    /// Who writes review `id`, unless Shoal's reviewer does.
    pub(crate) async fn writer_of(&self, id: ReviewId) -> Result<Option<Writer>> {
        self.store.read(move |db| store::writer(db, id)).await
    }

    /// Cancel the pending review `id` that `writer` wrote, or any for the
    /// user, with its threads.
    pub(crate) async fn cancel_written(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        writer: &Writer,
    ) -> Result<Review> {
        let review = self.stored(id).await?;
        ensure_writes(&review, writer)?;
        let (records, now) = (self.records.clone(), UnixTime::now());
        self.store
            .write(move |tx| {
                crate::store::ensure_moved(id, store::cancel(tx, id, now)?)?;
                records.threads().drop_review_threads(tx, id)
            })
            .await?;
        let workspace = daemon
            .spaces()
            .workspace_by_id(&review.workspace_id)
            .await?;
        daemon.threads().review_threads_changed(&workspace).await;
        self.review(daemon, id).await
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

/// Cancel the pending reviews the space `space` writes, and those of it,
/// with their threads, as its removal does in its transaction: their
/// comments reached nobody, and a restore could never submit them.
pub fn drop_pending_of_removed(
    tx: &Write<'_>,
    records: &dyn Records,
    space: &SpaceId,
) -> Result<()> {
    let mut pending = store::pending_by(tx, &Writer::Space(space.clone()))?;
    pending.extend(store::pending_of_workspace(tx, space)?);
    let now = UnixTime::now();
    for id in pending {
        // One that ended keeps what its end left of its threads.
        if store::cancel(tx, id, now)? == Transition::Moved {
            records.threads().drop_review_threads(tx, id)?;
        }
    }
    Ok(())
}

/// Refuse `writer` reviewing `workspace` when it is that workspace: a
/// space reviews the work of the spaces below it, which its scope reaches.
fn ensure_below(workspace: &Workspace, writer: &Writer) -> Result<()> {
    if *writer == Writer::Space(workspace.id.clone()) {
        bail!(
            "a space reviews the work of the spaces below it; ask for a review of your own with \
             shoal review run"
        );
    }
    Ok(())
}

/// Whether `writer` wrote `review`, or is the user, who acts on any.
fn writes(review: &Review, writer: &Writer) -> bool {
    match (&review.author, writer) {
        (_, Writer::User) => true,
        (crate::reviews::Author::Space { space }, Writer::Space(id)) => space.id == *id,
        _ => false,
    }
}

/// Refuse `writer` acting on `review` unless it wrote it; the user acts on
/// any.
fn ensure_writes(review: &Review, writer: &Writer) -> Result<()> {
    ensure!(
        writes(review, writer),
        "review {} is {}'s, who submits or cancels it",
        review.id,
        review.author.label()
    );
    Ok(())
}

#[cfg(test)]
mod tests;
