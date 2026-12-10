use serde_json::json;
use shoal_forge_types::{
    ForgeRepo,
    ci::commit_status::{CommitStatus, StatusState},
    raw::HttpMethod,
};
use shoal_refs::CommitId;

use super::GitLab;
use crate::{
    ci::statuses::StatusPosts,
    transport::api::{Request, TransportRequests},
};

impl StatusPosts for GitLab {
    /// GitLab names a status's context its `name`, and a status that
    /// waits for nothing runs.
    fn status_post(&self, repo: &ForgeRepo, commit: &CommitId, status: &CommitStatus) -> Request {
        let state = match status.state {
            StatusState::Pending => "running",
            StatusState::Success => "success",
            StatusState::Failure => "failed",
        };
        let body = json!({
            "name": status.context,
            "state": state,
            "description": status.description,
            "target_url": status.target_url,
        });
        let endpoint = repo.repo_endpoint(&format!("statuses/{commit}"));
        Request::new(HttpMethod::Post, endpoint, Some(body))
    }
}

#[cfg(test)]
mod tests;
