//! A PR's diff as the forge serves it: its head against its merge base with
//! the base branch, in Git's diff format, which `git apply` accepts.
use anyhow::Result;

use crate::transport::{account::Account, backend::LoginHint};
use shoal_forge_types::{
    ForgeRepo, backends::ForgeKind, items::reference::ItemRef, numbers::PullNumber,
};

/// How the forge serves a PR's diff.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait PullDiffs {
    /// The diff of PR `number` in Git's format.
    async fn pull_diff(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<u8>>;
}

/// Reading a PR's diff.
#[shoal_forge_derive::extension(pub PullDiffRequests)]
impl ForgeRepo {
    /// The diff of the PR `pull`, of this repository, in Git's format.
    pub async fn pull_diff(&self, account: &Account, pull: &ItemRef) -> Result<Vec<u8>> {
        pull.belongs_to(self)?;
        let kind = self.kind();
        let diff = kind.pull_diff(self, account, pull.pull()?).await;
        diff.hint_login(&kind)
    }
}

#[cfg(test)]
mod tests;
