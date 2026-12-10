//! GitHub's diff of a PR, which it serves for the PR's read in its diff
//! media type. Unlike its list of changed files, that diff keeps every
//! file's patch.
use anyhow::Result;

use super::GitHub;
use crate::{
    items::pull_diff::PullDiffs,
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{ForgeRepo, numbers::PullNumber};

const DIFF_MEDIA: &str = "application/vnd.github.diff";

impl PullDiffs for GitHub {
    async fn pull_diff(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<String> {
        let endpoint = repo.repo_endpoint(&format!("pulls/{number}"));
        let request = Request::get(endpoint).media(DIFF_MEDIA);
        Ok(repo.read_text(account, &request).await?.body)
    }
}
