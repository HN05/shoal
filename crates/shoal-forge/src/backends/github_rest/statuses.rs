use serde_json::json;
use shoal_forge_types::{ForgeRepo, ci::commit_status::CommitStatus, raw::HttpMethod};
use shoal_refs::CommitId;

use super::GitHubShapes;
use crate::{
    ci::statuses::StatusPosts,
    transport::api::{Request, TransportRequests},
};

impl<T: GitHubShapes> StatusPosts for T {
    fn status_post(&self, repo: &ForgeRepo, commit: &CommitId, status: &CommitStatus) -> Request {
        let body = json!({
            "context": status.context,
            "state": status.state.as_str(),
            "description": status.description,
            "target_url": status.target_url,
        });
        let endpoint = repo.repo_endpoint(&format!("statuses/{commit}"));
        Request::new(HttpMethod::Post, endpoint, Some(body))
    }
}

#[cfg(test)]
mod tests;
