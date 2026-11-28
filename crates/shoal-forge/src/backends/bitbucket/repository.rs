use anyhow::Result;
use serde_json::Value;

use super::literal;
use crate::{
    repo::{Repositories, RepositoryShapes},
    transport::{
        account::Account,
        api::{TransportRequests, encode},
        backend::RepositoryEndpoints,
    },
};
use shoal_forge_types::{ForgeRepo, backends::bitbucket::Bitbucket};

impl Repositories for Bitbucket {
    fn default_branch<'a>(&self, value: &'a Value) -> Option<&'a str> {
        value["mainbranch"]["name"].as_str()
    }
}

impl RepositoryEndpoints for Bitbucket {
    fn repo_endpoint(&self, repo: &ForgeRepo, path: &str) -> String {
        format!("repositories/{}/{path}", repo.path)
    }
}

impl RepositoryShapes for Bitbucket {
    async fn pushable(&self, repo: &ForgeRepo, account: &Account) -> Result<bool> {
        let query = encode(
            &format!("repository.full_name={}", literal(&repo.path)),
            false,
        );
        let endpoint = format!("user/permissions/repositories?q={query}");
        let grants = repo.pages(account, &endpoint).await?;
        Ok(grants
            .iter()
            .any(|grant| matches!(grant["permission"].as_str(), Some("write" | "admin"))))
    }
}
