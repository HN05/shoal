use anyhow::Result;

use crate::transport::account::Account;
use shoal_forge_types::{ForgeRepo, backends::ForgeKind, conventions::labels::uses::LabelUses};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait LabelCounts {
    /// Counts every open issue and PR with the repository's label `name`,
    /// or fails where the forge reports no complete total.
    async fn label_uses(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        name: &str,
    ) -> Result<LabelUses>;
}
