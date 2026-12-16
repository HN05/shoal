//! Importing people's reviews on a PR's forge as written reviews by their
//! author, whose line comments become threads that sync with the forge's,
//! as `docs/design/reviews.md` describes it.
use anyhow::Result;
use shoal_protocol::code::{CodeAt, Lines};
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;

use crate::{
    Reviews,
    daemon::{Daemon, FindingCode, ForgeCommentThread, ForgeThreads},
    forge::{
        activity::view::{Review as ForgeReview, ReviewComment, SubmittedReviewState},
        items::{action::same_user, reference::ItemRef},
    },
    model::{Space, Workspace},
    reviews::{ReviewId, ReviewTarget},
    store::{self, Commits, Opener, StoredForge, Submitted},
    sync::{
        self,
        records::{ForgeThread, LinkWriter, StoredLink},
    },
    written::MAX_SUMMARY_LEN,
};

pub(crate) mod baselines;

use baselines::{Baseline, BaselineWriter};

/// A review on the forge that Shoal imports.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Import<'a> {
    pub key: String,
    pub review: &'a ForgeReview,
    /// Whether the user wrote it.
    pub user: bool,
    /// Its line comments that start a forge thread.
    pub started: Vec<&'a ReviewComment>,
}

/// The reviews among `reviews` to import: those by anyone but `agent`, the
/// account Shoal posts as, that no dismissal withdrew, with a body, a line
/// comment that starts a thread, or a verdict, and whose key none of
/// `known` is. Each says whether `user`, the user's login, wrote it.
pub(crate) fn imports<'a>(
    reviews: &'a [ForgeReview],
    (agent, user): (&str, Option<&str>),
    known: &[String],
) -> Vec<Import<'a>> {
    (reviews.iter())
        .filter(|review| !same_user(&review.author, agent))
        .filter(|review| review.state != SubmittedReviewState::Dismissed)
        .filter_map(|review| {
            let key = key(review);
            let started: Vec<&ReviewComment> = (review.comments.iter())
                .filter(|comment| comment.id == comment.thread)
                .collect();
            let said = !review.body.trim().is_empty() || !started.is_empty();
            let judged = review.state != SubmittedReviewState::Commented;
            (!known.contains(&key) && (said || judged)).then(|| Import {
                key,
                review,
                user: user.is_some_and(|user| same_user(user, &review.author)),
                started,
            })
        })
        .collect()
}

/// What tells a forge review from the PR's others: its author, when they
/// submitted it and its verdict, since GitLab and Bitbucket give a person's
/// verdict no time.
fn key(review: &ForgeReview) -> String {
    format!("{} {} {}", review.author, review.submitted_at, review.state)
}

impl Reviews {
    /// Import the reviews `read` holds of `pull` that `owner`, the
    /// workspace that owns it, has not imported yet, each as a finished
    /// review by its author with a thread for each line comment that starts
    /// a forge thread, linked to it, and deliver each. The first read of a PR records its reviews as
    /// its baseline and imports none of them, since they predate the sync.
    /// A chat has no work of its own to review.
    pub(crate) async fn import_reviews(
        &self,
        daemon: &dyn Daemon,
        owner: &Space,
        pull: &ItemRef,
        read: &ForgeThreads,
    ) -> Result<()> {
        if owner.workdir.worktree().is_none() {
            return Ok(());
        }
        let state = self.store.state();
        let Some(baseline) = baselines::of(&state, &owner.id, pull) else {
            return self.record_baseline(owner, pull, read).await;
        };
        let mut known = store::forge_keys(&state, &owner.id);
        known.extend(baseline.keys);
        let imports = imports(&read.reviews, (&read.agent, read.user.as_deref()), &known);
        if imports.is_empty() {
            return Ok(());
        }
        let workspace = &daemon.spaces().workspace_by_id(&owner.id).await?;
        let head = daemon.worktrees().head(workspace).await?;
        let base = daemon.worktrees().diff_base(&workspace.id).await?;
        for import in imports {
            let id = self
                .record_import(workspace, pull, &import, (&head, &base))
                .await?;
            daemon.threads().review_threads_changed(workspace).await;
            self.deliver(daemon, id).await;
        }
        Ok(())
    }

    /// Record the reviews `read` holds as the baseline of `pull` in `owner`.
    async fn record_baseline(
        &self,
        owner: &Space,
        pull: &ItemRef,
        read: &ForgeThreads,
    ) -> Result<()> {
        let baseline = Baseline {
            workspace_id: owner.id.clone(),
            pull: pull.clone(),
            keys: read.reviews.iter().map(key).collect(),
        };
        self.store
            .write(move |tx| {
                tx.put(&BaselineWriter::new(), baseline);
                Ok(())
            })
            .await
    }

    /// Record `import` as a finished review of `workspace` with its
    /// threads, each linked to its thread on `pull`; the review. It covers
    /// the commit the forge says it reviewed, against `base`, and no commit
    /// where the forge names none, since `workspace`'s HEAD may hold
    /// commits the forge never received; its threads then point at HEAD.
    async fn record_import(
        &self,
        workspace: &Workspace,
        pull: &ItemRef,
        import: &Import<'_>,
        (head, base): (&CommitId, &CommitId),
    ) -> Result<ReviewId> {
        let reviewed = import.review.commit.clone();
        let shown = reviewed.clone().unwrap_or_else(|| head.clone());
        let forge = StoredForge {
            login: import.review.author.clone(),
            user: import.user,
            key: import.key.clone(),
        };
        let comments: Vec<(ReviewComment, FindingCode)> = (import.started.iter())
            .map(|comment| ((*comment).clone(), code_of(comment, &shown)))
            .collect();
        let summary = summary(&import.review.body);
        let approve = import.review.state == SubmittedReviewState::Approved;
        let (records, workspace_id, pull, base) = (
            self.records.clone(),
            workspace.id.clone(),
            pull.clone(),
            base.clone(),
        );
        self.store
            .write(move |tx| {
                let now = UnixTime::now();
                let commits = reviewed.as_ref().map(|head| Commits { head, base: &base });
                let target = &ReviewTarget::Workspace;
                let opener = Opener::Forge(&forge);
                let id = store::insert(tx, &workspace_id, target, &opener, (None, None), now)?;
                for (comment, code) in &comments {
                    let opening = ForgeCommentThread {
                        review: id,
                        workspace: &workspace_id,
                        author: &comment.author,
                        body: &comment.body,
                        post: &sync::imported_text(&comment.author, &comment.body),
                        code: std::slice::from_ref(code),
                    };
                    let thread = records.threads().open_forge_comment(tx, &opening)?;
                    let opened = records.threads().threads(&tx.read(), &[thread])?;
                    let posts = opened.iter().flat_map(|thread| &thread.posts);
                    let link = StoredLink {
                        thread,
                        review: id,
                        workspace_id: workspace_id.clone(),
                        pull: pull.clone(),
                        forge: ForgeThread::Found {
                            comment: comment.id,
                        },
                        carried: posts.map(|post| post.number).collect(),
                        imported: Vec::new(),
                        // A thread resolved on the forge dismisses its
                        // comment on the next pass.
                        resolved: false,
                    };
                    tx.put(&LinkWriter::new(), link);
                }
                let submitted = Submitted {
                    commits,
                    summary: summary.as_deref(),
                    approve,
                };
                let moved = store::submit(tx, &*records, id, &workspace_id, &submitted, now)?;
                store::ensure_moved(moved)?;
                Ok(id)
            })
            .await
    }
}

/// Where `comment` is in `commit`: the line it is on, where the forge says.
fn code_of(comment: &ReviewComment, commit: &CommitId) -> FindingCode {
    let lines = (comment.line)
        .and_then(|line| u32::try_from(line).ok())
        .and_then(|line| {
            Some(Lines {
                start: line.checked_sub(1)?,
                end: line,
            })
        });
    FindingCode {
        commit: commit.clone(),
        at: CodeAt {
            path: comment.path.clone(),
            lines,
            blob: None,
        },
        snippet: None,
    }
}

/// A forge review's `body` as the summary an imported review keeps, cut
/// to the length a summary takes; none for an empty one.
fn summary(body: &str) -> Option<String> {
    let body = body.trim();
    if body.is_empty() {
        return None;
    }
    let mut end = body.len().min(MAX_SUMMARY_LEN);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    Some(body[..end].to_owned())
}

#[cfg(test)]
mod tests;
