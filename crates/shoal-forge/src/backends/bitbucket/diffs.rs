//! Bitbucket's diff of a pull request, which it serves by redirecting to
//! the diff of the pull request's commits.
use anyhow::Result;

use super::Bitbucket;
use crate::{
    items::pull_diff::PullDiffs,
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{ForgeRepo, numbers::PullNumber};

impl PullDiffs for Bitbucket {
    async fn pull_diff(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<String> {
        let request = diff_request(repo, number);
        Ok(repo.read_text(account, &request).await?.body)
    }
}

fn diff_request(repo: &ForgeRepo, number: PullNumber) -> Request {
    let endpoint = repo.repo_endpoint(&format!("pullrequests/{number}/diff"));
    Request::get(endpoint).text().redirected()
}

#[cfg(test)]
mod tests;
