//! GitHub's issue dependencies, which link only issues, each named by its
//! ID across GitHub rather than its number.
use anyhow::{Context, Result};
use serde_json::Value;

use super::GitHub;
use crate::{
    items::dependency::{Dependencies, Listed},
    transport::{account::Account, api::TransportRequests, backend::LoginHint},
};
use shoal_forge_types::{ForgeRepo, items::link::LinkKind, numbers::IssueNumber};

impl Dependencies for GitHub {
    async fn list_dependencies(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        let endpoint = repo.repo_endpoint(&blocked_by(number));
        let issues = repo.pages(account, &endpoint).await.hint_login(self)?;
        issues.iter().map(listed).collect()
    }
}

/// The path of issue `number`'s blocking issues, under its repository.
fn blocked_by(number: IssueNumber) -> String {
    format!("issues/{number}/dependencies/blocked_by")
}

/// A blocking issue as GitHub lists it, with its repository's path from
/// its API URL.
fn listed(issue: &Value) -> Result<Listed> {
    let api_url = issue["repository_url"].as_str();
    let path = (api_url.and_then(|url| url.rsplit_once("/repos/")))
        .context("listed blocker has no repository")?
        .1;
    let kind = match issue["pull_request"].is_null() {
        true => LinkKind::Issue,
        false => LinkKind::Pr,
    };
    Ok(Listed {
        path: path.to_owned(),
        kind,
        number: (issue["number"].as_u64()).context("listed blocker has no number")?,
        open: issue["state"] == "open",
        id: Some(issue["id"].as_u64().context("listed blocker has no ID")?),
    })
}

#[cfg(test)]
mod tests;
