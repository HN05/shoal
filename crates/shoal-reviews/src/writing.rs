//! What a reviewer writes of the review it is asked for: its findings, the
//! reopens of findings whose problem remains, and the submit. Its findings
//! and reopens wait for the submit, which delivers them together.
use anyhow::{Context as _, Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    threads::{NewPost, Thread, ThreadNumber, ThreadOpening},
    time::UnixTime,
};

use crate::{
    Reviews, code,
    daemon::{Daemon, FindingThread},
    model::Workspace,
    reviews::{Review, ReviewId, ReviewState},
    store, validate,
};

impl Reviews {
    /// The pending review the reviewer in the space `space` writes, which
    /// its findings, reopens and submit go to.
    pub async fn reviewing(&self, space: &SpaceId) -> Result<Option<ReviewId>> {
        let space = space.clone();
        self.store
            .read(move |db| store::reviewing(db, &space))
            .await
    }

    /// Refuse while a reviewer writes a pending review of one of `spaces`,
    /// or one of them is a reviewer writing one.
    pub async fn ensure_no_review_written(&self, spaces: &[SpaceId]) -> Result<()> {
        let spaces = spaces.to_vec();
        let written = (self.store)
            .read(move |db| store::written_by_reviewers(db, &spaces))
            .await?;
        match written {
            None => Ok(()),
            Some(id) => anyhow::bail!(
                "a reviewer is writing review {id} of it; wait for it, or cancel it with shoal \
                 review cancel {id}"
            ),
        }
    }

    /// Open the finding `opening` gives as a `review` thread of pending
    /// review `id`, held until the review is submitted: its name the
    /// thread's, its body,
    /// else its name, the opening post, and its code, paths in the
    /// reviewer's workspace, the lines of the reviewed commit that post
    /// points at.
    pub async fn open_finding(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        opening: ThreadOpening,
    ) -> Result<Thread> {
        let writing = self.writing(daemon, id).await?;
        validate::message(&opening.name).context("invalid thread name")?;
        let severity = (opening.severity).context(
            "a finding says how much it matters with --severity blocker, should-fix or nit",
        )?;
        ensure!(
            !opening.code.is_empty(),
            "a finding points at the lines it means with --code PATH:FIRST-LAST"
        );
        let head =
            (writing.review.head.clone()).context("a reviewer's review records its commit")?;
        let (checkout, worktree) = (&writing.reviewer.path, &writing.reviewed.path);
        let code = code::in_checkout(checkout, worktree, &head, &opening.code).await?;
        let records = self.records.clone();
        let (reviewer, workspace) = (writing.reviewer.id.clone(), writing.reviewed.id.clone());
        let thread = self
            .store
            .write(move |tx| {
                ensure_pending(store::state(tx, id)?, id)?;
                let finding = FindingThread {
                    review: id,
                    reviewer: &reviewer,
                    workspace: &workspace,
                    severity,
                    title: &opening.name,
                    body: opening.body.as_deref().unwrap_or(&opening.name),
                    code: &code,
                };
                let thread = records.threads().open_finding(tx, &finding)?;
                records.threads().threads(&tx.read(), &[thread])
            })
            .await?;
        daemon
            .threads()
            .review_threads_changed(&writing.reviewed)
            .await;
        thread
            .into_iter()
            .next()
            .context("the finding's thread was not recorded")
    }

    /// Hold pending review `id`'s reopen of the finding `number`, which its
    /// workspace's agent resolved `fixed`, with `post` saying why its
    /// problem remains, until the review is submitted: the thread as it is
    /// until then; none when `number` names no such finding, for the post
    /// to go to its thread as any post does.
    pub async fn reopen_finding(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        number: ThreadNumber,
        post: &NewPost,
    ) -> Result<Option<Thread>> {
        let writing = self.writing(daemon, id).await?;
        let number = number.resolve(Some(writing.reviewed.number))?;
        let (records, workspace, reason) = (
            self.records.clone(),
            writing.reviewed.id.clone(),
            post.text.clone(),
        );
        let thread = self
            .store
            .write(move |tx| {
                ensure_pending(store::state(tx, id)?, id)?;
                let Some(thread) =
                    records
                        .threads()
                        .fixed_finding(&tx.read(), &workspace, number)?
                else {
                    return Ok(None);
                };
                ensure!(
                    !reason.trim().is_empty(),
                    "say why the problem of finding {number} remains",
                    number = number.thread()
                );
                store::reopens::hold(tx, id, thread, &reason)?;
                Ok(records
                    .threads()
                    .threads(&tx.read(), &[thread])?
                    .into_iter()
                    .next())
            })
            .await?;
        Ok(thread)
    }

    /// Submit pending review `id` as its reviewer does, with `summary`,
    /// approving the work when `approve`: it covers the commits its request
    /// recorded, posts the reopens it held, delivers its threads together,
    /// or a series' once its last review ends, and, for a PR, posts it
    /// there where its target asks to.
    pub async fn submit_reviewing(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        approve: bool,
        summary: Option<String>,
    ) -> Result<Review> {
        if let Some(summary) = &summary {
            crate::written::validate_summary(summary)?;
        }
        let writing = self.writing(daemon, id).await?;
        // A managed update waits for the review's posting and delivery.
        let _operation = self.gates.operation().await;
        let (records, workspace, now) = (
            self.records.clone(),
            writing.reviewed.id.clone(),
            UnixTime::now(),
        );
        let ends_request = self
            .store
            .write(move |tx| {
                let submitted = store::Submitted {
                    commits: None,
                    summary: summary.as_deref(),
                    approve,
                };
                let moved = store::submit(tx, &*records, id, &workspace, &submitted, now)?;
                store::ensure_moved(id, moved)?;
                store::ends_request(tx, id)
            })
            .await?;
        daemon
            .threads()
            .review_threads_changed(&writing.reviewed)
            .await;
        let review = self.stored(id).await?;
        self.post(daemon, &review, &writing.reviewed).await;
        if ends_request {
            self.deliver(daemon, id).await;
        }
        self.review(daemon, id).await
    }

    /// Pending review `id` with the reviewer's workspace and the reviewed
    /// one.
    async fn writing(&self, daemon: &dyn Daemon, id: ReviewId) -> Result<Writing> {
        let review = self.stored(id).await?;
        ensure_pending(Some(review.state), id)?;
        let reviewer =
            (review.reviewer()).with_context(|| format!("review {id} has no reviewer"))?;
        let reviewer = daemon.spaces().workspace_by_id(&reviewer.id).await?;
        let reviewed = daemon
            .spaces()
            .workspace_by_id(&review.workspace_id)
            .await?;
        Ok(Writing {
            review,
            reviewer,
            reviewed,
        })
    }
}

/// A pending review with the workspaces its reviewer writes it in and of.
struct Writing {
    review: Review,
    /// The reviewer's own workspace, at the reviewed commit.
    reviewer: Workspace,
    /// The workspace whose work it reviews, the reviewer's own for a PR
    /// reviewed without one.
    reviewed: Workspace,
}

/// Refuse review `id` unless its `state` is pending.
fn ensure_pending(state: Option<ReviewState>, id: ReviewId) -> Result<()> {
    match state {
        Some(ReviewState::Pending) => Ok(()),
        state => Err(store::refusal(id, state)),
    }
}
