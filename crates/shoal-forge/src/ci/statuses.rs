use anyhow::Result;
use shoal_forge_types::{ForgeRepo, backends::ForgeKind, ci::commit_status::CommitStatus};
use shoal_refs::CommitId;

use crate::transport::{
    account::Account,
    api::{Request, TransportRequests},
};

/// How the forge takes a commit status.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait StatusPosts {
    /// The request that posts `status` on `commit` of `repo`.
    fn status_post(&self, repo: &ForgeRepo, commit: &CommitId, status: &CommitStatus) -> Request;
}

/// Posting commit statuses.
#[shoal_forge_derive::extension(pub StatusRequests)]
impl ForgeRepo {
    /// Post `status` on `commit` as `account`, replacing the status of the
    /// same context there.
    pub async fn post_status(
        &self,
        account: &Account,
        commit: &CommitId,
        status: &CommitStatus,
    ) -> Result<()> {
        let request = self.kind().status_post(self, commit, status);
        self.send(account, &request).await?;
        Ok(())
    }
}
