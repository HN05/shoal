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

/// Unlike GitHub's list of changed files, the diff in this media type keeps
/// every file's patch.
const DIFF_MEDIA: &str = "application/vnd.github.diff";

impl PullDiffs for GitHub {
    async fn pull_diff(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<u8>> {
        let endpoint = repo.repo_endpoint(&format!("pulls/{number}"));
        let request = Request::get(endpoint).media(DIFF_MEDIA);
        repo.read_bytes(account, &request).await
    }
}
