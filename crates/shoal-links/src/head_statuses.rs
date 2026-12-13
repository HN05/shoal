use std::collections::VecDeque;
use std::sync::Mutex;

use anyhow::Result;
use shoal_daemon_base::log;
use shoal_forge::{ci::statuses::StatusRequests, updates::Snapshot};
use shoal_forge_types::{
    ForgeRepo,
    ci::{check_state::CheckState, commit_status::CommitStatus},
    items::{link::LinkKind, reference::ItemRef},
    updates::SnapshotState,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_refs::CommitId;

use crate::{Links, daemon::Daemon};

mod attested;
mod review;

/// How many statuses a [`CommitStatuses`] remembers.
const REMEMBERED_STATUSES: usize = 1024;

/// The head of an open PR a space follows, with the checks the poll read
/// on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolledHead {
    pub pr: ItemRef,
    pub head: CommitId,
    pub local_branch: Option<shoal_refs::BranchName>,
    pub checks: Vec<(String, CheckState)>,
}

impl PolledHead {
    /// The head of the PR `pr` that `snapshot` shows open; none for another
    /// kind of item, a PR that is not open, or one whose head the poll did
    /// not read.
    pub fn of(pr: &ItemRef, snapshot: &Snapshot) -> Option<Self> {
        let open = pr.kind() == LinkKind::Pr && snapshot.state() == Some(SnapshotState::Open);
        let head = snapshot.head().filter(|_| open)?;
        Some(Self {
            pr: pr.clone(),
            head: head.clone(),
            local_branch: snapshot.local_head_branch.clone(),
            checks: (snapshot.head_checks())
                .map(|(name, state)| (name.to_owned(), state))
                .collect(),
        })
    }
}

/// The latest status of each context on the commits a status was recorded
/// on last, in memory. The forge's checks say only a status's state, so
/// what this daemon posted is known only from here.
#[derive(Default)]
pub struct CommitStatuses(Mutex<VecDeque<(PostedOn, CommitStatus)>>);

/// A commit of a repository, which another repository may hold too, with
/// statuses of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PostedOn {
    repository: String,
    commit: CommitId,
}

impl PostedOn {
    fn new(forge: &ForgeRepo, commit: &CommitId) -> Self {
        Self {
            repository: forge.repository_url(),
            commit: commit.clone(),
        }
    }
}

impl CommitStatuses {
    /// The status of `context` on `commit`, if one was recorded.
    fn of(&self, commit: &PostedOn, context: &str) -> Option<CommitStatus> {
        self.lock()
            .iter()
            .find(|(posted, status)| posted == commit && status.context == context)
            .map(|(_, status)| status.clone())
    }

    /// Every status recorded on `commit`.
    fn all_of(&self, commit: &PostedOn) -> Vec<CommitStatus> {
        (self.lock().iter())
            .filter(|(posted, _)| posted == commit)
            .map(|(_, status)| status.clone())
            .collect()
    }

    /// Record `status` on `commit` in place of the one of its context.
    fn record(&self, commit: PostedOn, status: CommitStatus) {
        let mut recorded = self.lock();
        recorded.retain(|(posted, kept)| *posted != commit || kept.context != status.context);
        recorded.push_back((commit, status));
        if recorded.len() > REMEMBERED_STATUSES {
            recorded.pop_front();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<(PostedOn, CommitStatus)>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The status to post on a head that should carry `wanted`, whose
/// `checks` the forge reports, and on which this daemon last posted
/// `posted` under its context: `wanted` once it differs from what was
/// posted, or the forge shows its context in another state, as after
/// another machine posted there; none otherwise.
pub fn status_to_post(
    wanted: Option<CommitStatus>,
    checks: &[(String, CheckState)],
    posted: Option<&CommitStatus>,
) -> Option<CommitStatus> {
    let wanted = wanted?;
    let shown = (checks.iter()).find(|(name, _)| *name == wanted.context);
    let stale = shown.is_some_and(|(_, state)| !wanted.state.shows(*state));
    (posted != Some(&wanted) || stale).then_some(wanted)
}

impl Links {
    /// Post the statuses each of `heads`, PRs the space `id` follows,
    /// should carry where the forge lacks them: the checks Shoal attested
    /// there and the review status. A failure is logged, and the next poll
    /// tries again.
    pub(crate) async fn post_polled_statuses(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        heads: Vec<PolledHead>,
    ) {
        for head in heads {
            if let Err(error) = self.post_polled_head_statuses(daemon, id, &head).await {
                log!(
                    "could not post the statuses of {} at {}: {error:#}",
                    head.pr,
                    head.head.short()
                );
            }
        }
    }

    /// Post the statuses of `head`, which Shoal just pushed from
    /// `workspace`, before the next poll reads it.
    pub(crate) async fn post_pushed_statuses(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        head: &CommitId,
    ) {
        let posted = async {
            let forge = self.forges.origin_forge(&workspace.path).await?;
            self.post_attested_statuses(&forge, head, &[]).await;
            (self.post_review_status(daemon, workspace, &forge, head, &[])).await
        };
        if let Err(error) = posted.await {
            log!(
                "could not post the statuses of {} at {}: {error:#}",
                workspace.name,
                head.short()
            );
        }
    }

    async fn post_polled_head_statuses(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        head: &PolledHead,
    ) -> Result<()> {
        let forge = self.forges.item_forge(&head.pr).await?;
        (self.post_attested_statuses(&forge, &head.head, &head.checks)).await;
        self.post_polled_review_status(daemon, id, &forge, head)
            .await
    }

    /// Post `wanted` on `head` of `forge` as the agent account, where
    /// [`status_to_post`] finds that the forge, whose `checks` there are
    /// known, lacks it.
    async fn post_status_where_lacking(
        &self,
        forge: &ForgeRepo,
        head: &CommitId,
        wanted: Option<CommitStatus>,
        checks: &[(String, CheckState)],
    ) -> Result<()> {
        let posted_on = PostedOn::new(forge, head);
        let posted = (wanted.as_ref())
            .and_then(|wanted| self.posted_statuses.of(&posted_on, &wanted.context));
        let Some(status) = status_to_post(wanted, checks, posted.as_ref()) else {
            return Ok(());
        };
        let account = self.forges.agent_account();
        forge.post_status(&account, head, &status).await?;
        self.poll_history.changed_commit(forge, head);
        self.posted_statuses.record(posted_on, status);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
