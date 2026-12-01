//! GitLab's "is blocked by" issue links, which link only issues and need a
//! plan with blocking links.
use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::GitLab;
use crate::{
    items::dependency::{Dependencies, Listed},
    transport::{
        account::Account,
        api::{Refusal, Request, TransportRequests},
        backend::LoginHint,
    },
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        dependency::{Dependency, Unrecordable},
        link::LinkKind,
        reference::ItemRef,
    },
    numbers::IssueNumber,
    raw::HttpMethod,
};

/// The type of a link from an issue to one that blocks it.
const BLOCKED_BY: &str = "is_blocked_by";

impl Dependencies for GitLab {
    fn blocking_kinds(&self) -> &'static [LinkKind] {
        &[LinkKind::Issue]
    }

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

    async fn add_dependency(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
        blocker: &ItemRef,
    ) -> Result<Result<(), Unrecordable>> {
        let request = add_request(repo, number, blocker);
        match repo.send_refusable(account, &request, &[403]).await? {
            Ok(_) => Ok(Ok(())),
            Err(refusal) => match unrecordable(&refusal) {
                Some(reason) => Ok(Err(reason)),
                None => Err(refusal.failure(&request)).hint_login(self),
            },
        }
    }

    async fn remove_dependency(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
        dependency: &Dependency,
    ) -> Result<()> {
        let id = (dependency.id).context("GitLab removes a dependency by its link's ID")?;
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/links/{id}"));
        let request = Request::new(HttpMethod::Delete, endpoint, None);
        repo.send(account, &request).await.hint_login(self)?;
        Ok(())
    }
}

/// The request that links `blocker` as blocking issue `number`.
fn add_request(repo: &ForgeRepo, number: IssueNumber, blocker: &ItemRef) -> Request {
    let endpoint = repo.repo_endpoint(&format!("issues/{number}/links"));
    let body = json!({
        "target_project_id": blocker.repository().path,
        "target_issue_iid": blocker.number().get(),
        "link_type": BLOCKED_BY,
    });
    Request::new(HttpMethod::Post, endpoint, Some(body))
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

/// Why GitLab would not record a dependency, as its refusal tells: a plan
/// without blocking links refuses them.
fn unrecordable(refusal: &Refusal) -> Option<Unrecordable> {
    let plan = refusal
        .message
        .contains("not available for current license");
    (refusal.status == 403 && plan).then_some(Unrecordable::Plan)
}

#[cfg(test)]
mod tests;
