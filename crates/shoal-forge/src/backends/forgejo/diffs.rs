//! Forgejo's diff of a PR, which it serves as a file of the PR.
use anyhow::Result;

use super::Forgejo;
use crate::{
    items::pull_diff::PullDiffs,
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{ForgeRepo, numbers::PullNumber};

impl PullDiffs for Forgejo {
    async fn pull_diff(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<String> {
        let endpoint = repo.repo_endpoint(&format!("pulls/{number}.diff"));
        let request = Request::get(endpoint).text();
        Ok(repo.read_text(account, &request).await?.body)
    }
}
