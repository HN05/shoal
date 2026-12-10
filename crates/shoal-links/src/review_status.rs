use std::collections::VecDeque;
use std::sync::Mutex;

use anyhow::Result;
use shoal_daemon_base::log;
use shoal_forge::{RepoRequests, ci::statuses::StatusRequests, updates::Snapshot};
use shoal_forge_types::{
    ForgeRepo,
    ci::{check_state::CheckState, commit_status::CommitStatus},
    items::{link::LinkKind, reference::ItemRef},
    updates::SnapshotState,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_refs::CommitId;

use crate::{Links, daemon::Daemon, merge_review::pull_owner};

/// How many commits [`PostedStatuses`] remembers the statuses of.
const REMEMBERED_COMMITS: usize = 1024;

/// The head of an open PR a space follows, with the checks the poll read
/// on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolledHead {
    pub pr: ItemRef,
    pub head: CommitId,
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
            checks: (snapshot.head_checks())
                .map(|(name, state)| (name.to_owned(), state))
                .collect(),
        })
    }
}

/// The statuses this daemon posted, for the commits it posted on last. The
/// forge's checks say only a status's state, so its description is known
/// only from here.
#[derive(Default)]
pub struct PostedStatuses(Mutex<VecDeque<(PostedOn, CommitStatus)>>);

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

impl PostedStatuses {
    fn on(&self, commit: &PostedOn) -> Option<CommitStatus> {
        let posted = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (posted.iter())
            .find(|(posted, _)| posted == commit)
            .map(|(_, status)| status.clone())
    }

    fn record(&self, commit: PostedOn, status: CommitStatus) {
        let mut posted = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        posted.retain(|(posted, _)| *posted != commit);
        posted.push_back((commit, status));
        if posted.len() > REMEMBERED_COMMITS {
            posted.pop_front();
        }
    }
}

/// The status to post on a head whose reviews give `wanted`, whose
/// `checks` the forge reports, and on which this daemon last posted
/// `posted`: `wanted` once it differs from what was posted, or the forge
/// shows its context in another state, as after another machine posted
/// there; none otherwise.
pub fn status_to_post(
    wanted: Option<CommitStatus>,
    checks: &[(String, CheckState)],
    posted: Option<&CommitStatus>,
) -> Option<CommitStatus> {
    let wanted = wanted?;
    let shown = (checks.iter()).find(|(name, _)| name == wanted.context);
    let stale = shown.is_some_and(|(_, state)| !wanted.state.shows(*state));
    (posted != Some(&wanted) || stale).then_some(wanted)
}

impl Links {
    /// Post the review status each of `heads`, PRs the space `id` follows,
    /// should carry where the forge lacks it. A failure is logged, and the
    /// next poll tries again.
    pub(crate) async fn post_review_statuses(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        heads: Vec<PolledHead>,
    ) {
        for head in heads {
            if let Err(error) = self.post_polled_review_status(daemon, id, &head).await {
                log!(
                    "could not post the review status of {} at {}: {error:#}",
                    head.pr,
                    head.head.short()
                );
            }
        }
    }

    /// Post the review status of `head`, which Shoal just pushed from
    /// `workspace`, before the next poll reads it.
    pub(crate) async fn post_pushed_review_status(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        head: &CommitId,
    ) {
        let posted = async {
            let forge = self.forges.origin_forge(&workspace.path).await?;
            (self.post_review_status(daemon, workspace, &forge, head, &[])).await
        };
        if let Err(error) = posted.await {
            log!(
                "could not post the review status of {} at {}: {error:#}",
                workspace.name,
                head.short()
            );
        }
    }

    async fn post_polled_review_status(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        head: &PolledHead,
    ) -> Result<()> {
        let forge = self.forges.item_forge(&head.pr).await?;
        let Some(owner) = self.review_owner(daemon, id, &forge, &head.pr).await? else {
            return Ok(());
        };
        (self.post_review_status(daemon, &owner, &forge, &head.head, &head.checks)).await
    }

    /// Post on `head` the status the reviews of `owner` give it, as the
    /// agent account, where [`status_to_post`] finds the forge lacks it.
    async fn post_review_status(
        &self,
        daemon: &dyn Daemon,
        owner: &Workspace,
        forge: &ForgeRepo,
        head: &CommitId,
        checks: &[(String, CheckState)],
    ) -> Result<()> {
        let wanted = daemon.reviews().head_status(owner, head).await?;
        let posted_on = PostedOn::new(forge, head);
        let posted = self.posted_statuses.on(&posted_on);
        let Some(status) = status_to_post(wanted, checks, posted.as_ref()) else {
            return Ok(());
        };
        let account = self.forges.agent_account();
        forge.post_status(&account, head, &status).await?;
        self.posted_statuses.record(posted_on, status);
        Ok(())
    }

    /// The workspace whose reviews are those of the PR `pr` on `forge`,
    /// which the space `id` follows, as a review request of it finds it:
    /// the one of the space's repository that owns the PR's head, else the
    /// PR's top-level reviewer, if any.
    async fn review_owner(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        forge: &ForgeRepo,
        pr: &ItemRef,
    ) -> Result<Option<Workspace>> {
        let space = daemon.spaces().find_space(id).await?;
        let repository = space.as_ref().and_then(|space| space.repository_id());
        let pull = forge.pull_request(&self.forges.agent_account(), pr).await?;
        match pull_owner(daemon, repository, &pull).await? {
            Some(owner) => Ok(Some(owner)),
            None => daemon.reviews().pull_reviewer(pr).await,
        }
    }
}

#[cfg(test)]
mod tests;
