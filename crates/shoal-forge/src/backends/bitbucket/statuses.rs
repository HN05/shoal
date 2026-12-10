use serde_json::json;
use shoal_forge_types::{
    ForgeRepo,
    ci::commit_status::{CommitStatus, StatusState},
    raw::HttpMethod,
};
use shoal_refs::CommitId;

use super::Bitbucket;
use crate::{
    ci::statuses::StatusPosts,
    transport::api::{Request, TransportRequests},
};

impl StatusPosts for Bitbucket {
    /// Bitbucket keeps a build status by its `key` and requires a link,
    /// which falls back to the commit's page.
    fn status_post(&self, repo: &ForgeRepo, commit: &CommitId, status: &CommitStatus) -> Request {
        let state = match status.state {
            StatusState::Pending => "INPROGRESS",
            StatusState::Success => "SUCCESSFUL",
            StatusState::Failure => "FAILED",
        };
        let url = (status.target_url.clone())
            .unwrap_or_else(|| format!("{}/commits/{commit}", repo.repository_url()));
        let body = json!({
            "key": status.context,
            "name": status.context,
            "state": state,
            "description": status.description,
            "url": url,
        });
        let endpoint = repo.repo_endpoint(&format!("commit/{commit}/statuses/build"));
        Request::new(HttpMethod::Post, endpoint, Some(body))
    }
}

#[cfg(test)]
mod tests;
