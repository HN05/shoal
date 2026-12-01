//! Forgejo's issue dependencies, which take PRs too, since its PRs are
//! issues. Forgejo answers 404 where the repository has them turned off.
use anyhow::{Context, Result};
use serde_json::Value;

use super::Forgejo;
use crate::{
    items::{
        dependency::{Dependencies, Listed},
        item::text,
    },
    transport::{account::Account, api::TransportRequests, backend::LoginHint},
};
use shoal_forge_types::{ForgeRepo, items::link::LinkKind, numbers::IssueNumber};

impl Dependencies for Forgejo {
    /// An issue whose repository has dependencies turned off has none.
    async fn list_dependencies(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/dependencies"));
        let issues = match repo.pages(account, &endpoint).await {
            Ok(issues) => issues,
            Err(error) => {
                return match records_dependencies(repo, account).await? {
                    true => Err(error).hint_login(self),
                    false => Ok(Vec::new()),
                };
            }
        };
        (issues.iter())
            .filter_map(|issue| listed(issue).transpose())
            .collect()
    }
}

/// A blocker as Forgejo lists it; none for one the account cannot read,
/// which Forgejo lists without its repository.
fn listed(issue: &Value) -> Result<Option<Listed>> {
    let Some(path) = text(&issue["repository"]["full_name"]).filter(|path| !path.is_empty()) else {
        return Ok(None);
    };
    let kind = match issue["pull_request"].is_null() {
        true => LinkKind::Issue,
        false => LinkKind::Pr,
    };
    Ok(Some(Listed {
        path,
        kind,
        number: (issue["number"].as_u64()).context("listed blocker has no number")?,
        open: issue["state"] == "open",
        id: None,
    }))
}

/// Whether the repository has issues with dependencies turned on.
async fn records_dependencies(repo: &ForgeRepo, account: &Account) -> Result<bool> {
    Ok(dependencies_on(&repo.read_repository(account).await?))
}

/// Whether `repository`, as Forgejo reports it, has its own issues with
/// dependencies turned on.
fn dependencies_on(repository: &Value) -> bool {
    repository["has_issues"] == true
        && repository["internal_tracker"]["enable_issue_dependencies"] == true
}

#[cfg(test)]
mod tests;
