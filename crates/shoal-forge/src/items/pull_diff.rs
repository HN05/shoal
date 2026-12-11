use anyhow::Result;

use crate::transport::{account::Account, backend::LoginHint};
use shoal_forge_types::{
    ForgeRepo, backends::ForgeKind, items::reference::ItemRef, numbers::PullNumber,
};

/// A PR's diff is its head against its merge base with the base branch, in
/// Git's diff format, which `git apply` accepts.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait PullDiffs {
    async fn pull_diff(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<u8>>;
}

#[shoal_forge_derive::extension(pub PullDiffRequests)]
impl ForgeRepo {
    pub async fn pull_diff(&self, account: &Account, pull: &ItemRef) -> Result<Vec<u8>> {
        pull.belongs_to(self)?;
        let kind = self.kind();
        let diff = kind.pull_diff(self, account, pull.pull()?).await;
        diff.hint_login(&kind)
    }
}

#[cfg(test)]
mod tests;
