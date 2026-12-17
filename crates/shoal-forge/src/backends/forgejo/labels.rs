use anyhow::Result;

use super::Forgejo;
use crate::{
    backends::rest::list::listed_total,
    conventions::labels::{change::LabelWrites, uses::LabelCounts},
    transport::{account::Account, api::encode},
};
use shoal_forge_types::{
    ForgeRepo,
    conventions::labels::{LabelRefusal, uses::LabelUses},
};

impl LabelWrites for Forgejo {
    fn renamed_label_field(&self) -> &'static str {
        "name"
    }
}

impl LabelCounts for Forgejo {
    /// The issue list filters by the names of the repository's own labels,
    /// which it separates by commas, and lists open drafts with open PRs.
    async fn label_uses(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        name: &str,
    ) -> Result<LabelUses> {
        let uncounted = |reason| LabelRefusal::Uncounted {
            name: name.into(),
            reason,
        };
        if name.contains(',') {
            return Err(
                uncounted("Forgejo reads a comma as a separator between label names").into(),
            );
        }
        let total = async |kind| -> Result<u64> {
            let endpoint = format!(
                "issues?state=open&type={kind}&labels={}&limit=1",
                encode(name, false)
            );
            let total = listed_total(repo, account, &endpoint, "x-total-count").await?;
            Ok(total.ok_or_else(|| uncounted("Forgejo reported no total"))?)
        };
        Ok(LabelUses {
            open_issues: total("issues").await?,
            open_prs: total("pulls").await?,
        })
    }
}
