//! The review status, `shoal/review`, which a head's reviews give it.
use anyhow::Result;
use shoal_forge::RepoRequests;
use shoal_forge_types::{ForgeRepo, ci::check_state::CheckState, items::reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_refs::CommitId;

use super::PolledHead;
use crate::{Links, daemon::Daemon, merge_review::pull_owner};

impl Links {
    /// Post the review status of the polled `head` of `forge`, which the
    /// space `id` follows, from the reviews of the PR's owner.
    pub(super) async fn post_polled_review_status(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        forge: &ForgeRepo,
        head: &PolledHead,
    ) -> Result<()> {
        let Some(owner) = self.review_owner(daemon, id, forge, &head.pr).await? else {
            return Ok(());
        };
        (self.post_review_status(daemon, &owner, forge, &head.head, &head.checks)).await
    }

    /// Post on `head` the status the reviews of `owner` give it, where the
    /// forge, whose `checks` there are known, lacks it.
    pub(super) async fn post_review_status(
        &self,
        daemon: &dyn Daemon,
        owner: &Workspace,
        forge: &ForgeRepo,
        head: &CommitId,
        checks: &[(String, CheckState)],
    ) -> Result<()> {
        let wanted = daemon.reviews().head_status(owner, head).await?;
        (self.post_status_where_lacking(forge, head, wanted, checks)).await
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
