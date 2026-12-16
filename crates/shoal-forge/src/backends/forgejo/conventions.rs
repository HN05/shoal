use anyhow::Result;
use serde_json::Value;

use super::{Forgejo, organization};
use crate::{
    conventions::{Conventions, labels::Listed},
    transport::{account::Account, api::TransportRequests},
};
use shoal_forge_types::{ForgeRepo, conventions::labels::LabelSource};

impl Conventions for Forgejo {
    /// An organization's labels, which its repositories' items take too, are
    /// listed apart from the repository's own.
    async fn labels(&self, repo: &ForgeRepo, account: &Account) -> Result<Vec<Listed>> {
        let endpoint = repo.repo_endpoint("labels");
        let (own, organization) = tokio::try_join!(
            repo.pages(account, &endpoint),
            organization::labels(repo, account),
        )?;
        let listed = |source| move |label| Listed { label, source };
        Ok(own
            .into_iter()
            .map(listed(LabelSource::Repository))
            .chain(organization.into_iter().map(listed(LabelSource::Inherited)))
            .collect())
    }

    fn exclusive_label(&self, _name: &str, label: &Value) -> bool {
        label["exclusive"].as_bool().unwrap_or(false)
    }
}
