//! GitLab's "is blocked by" issue links, which link only issues and need a
//! plan with blocking links.
use anyhow::{Context, Result};
use serde_json::Value;

use super::GitLab;
use crate::{
    items::dependency::{Dependencies, Listed},
    transport::{account::Account, api::TransportRequests, backend::LoginHint},
};
use shoal_forge_types::{ForgeRepo, items::link::LinkKind, numbers::IssueNumber};

/// The type of a link from an issue to one that blocks it.
const BLOCKED_BY: &str = "is_blocked_by";

impl Dependencies for GitLab {
    async fn list_dependencies(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/links"));
        let links = repo.pages(account, &endpoint).await.hint_login(self)?;
        (links.iter())
            .filter(|link| link["link_type"] == BLOCKED_BY)
            .map(listed)
            .collect()
    }
}

/// A blocking link as GitLab lists it, with the project's path from the
/// issue's web URL, which ends in `/-/` and the issue's route.
fn listed(link: &Value) -> Result<Listed> {
    let url = link["web_url"]
        .as_str()
        .context("linked issue has no URL")?;
    let path = (url.split_once("://"))
        .and_then(|(_, rest)| rest.split_once('/'))
        .and_then(|(_, path)| path.split_once("/-/"))
        .with_context(|| format!("{url} names no project"))?
        .0;
    Ok(Listed {
        path: path.to_owned(),
        kind: LinkKind::Issue,
        number: (link["iid"].as_u64()).context("linked issue has no number")?,
        open: link["state"] == "opened",
        id: Some(link["issue_link_id"].as_u64().context("link has no ID")?),
    })
}

#[cfg(test)]
mod tests;
