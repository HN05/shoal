//! The review status, `shoal/review`, which a head's reviews give it.
use anyhow::Result;
use shoal_forge_types::{ForgeRepo, ci::check_state::CheckState};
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
        let Some(owner) = self.review_owner(daemon, id, head).await? else {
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

    /// Sync the reviews of the polled `head`'s PR, which the space `id`
    /// follows, in the workspace whose reviews the PR's are.
    pub(crate) async fn sync_polled_reviews(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        head: &PolledHead,
    ) -> Result<()> {
        match self.review_owner(daemon, id, head).await? {
            Some(owner) => daemon.reviews().sync_published(&owner.id, &head.pr).await,
            None => Ok(()),
        }
    }

    async fn review_owner(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        head: &PolledHead,
    ) -> Result<Option<Workspace>> {
        let space = daemon.spaces().find_space(id).await?;
        let repository = space.as_ref().and_then(|space| space.repository_id());
        match pull_owner(daemon, repository, &head.pr, head.local_branch.as_ref()).await? {
            Some(owner) => Ok(Some(owner)),
            None => daemon.reviews().pull_reviewer(&head.pr).await,
        }
    }
}
