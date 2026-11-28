//! GitLab's repository endpoints and push access.
use anyhow::Result;

use crate::{
    repo::{Repositories, RepositoryShapes},
    transport::{
        account::Account,
        api::{Request, TransportRequests, encode},
        backend::{LoginHint, RepositoryEndpoints},
    },
};
use shoal_forge_types::{ForgeRepo, backends::gitlab::GitLab};

impl RepositoryEndpoints for GitLab {
    fn repo_endpoint(&self, repo: &ForgeRepo, path: &str) -> String {
        format!("projects/{}/{path}", encode(&repo.path, false))
    }
}

impl RepositoryShapes for GitLab {
    /// Developers and above may push.
    async fn pushable(&self, repo: &ForgeRepo, account: &Account) -> Result<bool> {
        let project = repo
            .send(
                account,
                &Request::get(format!("projects/{}", encode(&repo.path, false))),
            )
            .await
            .hint_login(self)?;
        let access = ["project_access", "group_access"]
            .iter()
            .filter_map(|scope| project["permissions"][scope]["access_level"].as_u64())
            .max();
        Ok(access.is_some_and(|level| level >= 30))
    }
}

impl Repositories for GitLab {}
